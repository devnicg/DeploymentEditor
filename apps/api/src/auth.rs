//! OIDC sign-in (authorization code with PKCE) and server-side sessions.

use axum::extract::{FromRequestParts, Query, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, Method};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use base64::Engine;
use openidconnect::core::{CoreAuthenticationFlow, CoreClient, CoreProviderMetadata};
use openidconnect::{
    AuthorizationCode, ClientId, ClientSecret, CsrfToken, IssuerUrl, Nonce, OAuth2TokenResponse, PkceCodeChallenge,
    PkceCodeVerifier, RedirectUrl, Scope, TokenResponse,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::{AuthMode, Oidc};
use crate::crypto;
use crate::error::{ApiError, Result};
use crate::state::App;

const SESSION_COOKIE: &str = "__Host-de_session";
const LOGIN_COOKIE: &str = "__Host-de_login";

/// The signed-in user of a request. Extracting it also enforces CSRF
/// protection on every state-changing method.
pub struct Session {
    pub user_id: Uuid,
    pub name: String,
    pub csrf: String,
    token_hash: Vec<u8>,
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|p| p.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

fn set_cookie(name: &str, value: &str, max_age: i64) -> String {
    // SameSite=Lax so the cookie survives the redirect back from the identity provider.
    format!("{name}={value}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age={max_age}")
}

impl FromRequestParts<App> for Session {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        let token = cookie(&parts.headers, SESSION_COOKIE).ok_or(ApiError::Unauthorized)?;
        let token_hash = crypto::hash(token);
        let row: Option<(Uuid, String, String)> = sqlx::query_as(
            "UPDATE sessions s SET last_seen = now() FROM users u \
             WHERE s.token_hash = $1 AND u.id = s.user_id \
               AND s.last_seen > now() - interval '2 hours' AND s.created_at > now() - interval '12 hours' \
             RETURNING u.id, u.name, s.csrf",
        )
        .bind(&token_hash)
        .fetch_optional(&app.db)
        .await?;
        let (user_id, name, csrf) = row.ok_or(ApiError::Unauthorized)?;
        if !matches!(parts.method, Method::GET | Method::HEAD) {
            if let Some(origin) = parts.headers.get(header::ORIGIN) {
                if origin.as_bytes() != app.config.base_url.as_bytes() {
                    return Err(ApiError::Forbidden("Cross-origin request refused.".into()));
                }
            }
            let sent = parts.headers.get("x-csrf-token").and_then(|v| v.to_str().ok()).unwrap_or("");
            if crypto::hash(sent) != crypto::hash(&csrf) {
                return Err(ApiError::Forbidden("Your session changed. Reload the page.".into()));
            }
        }
        Ok(Session { user_id, name, csrf, token_hash })
    }
}

async fn start_session(app: &App, subject: &str, name: &str) -> Result<String> {
    let (user_id,): (Uuid,) = sqlx::query_as(
        "INSERT INTO users (id, subject, name) VALUES ($1, $2, $3) \
         ON CONFLICT (subject) DO UPDATE SET name = EXCLUDED.name RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(subject)
    .bind(name)
    .fetch_one(&app.db)
    .await?;
    let token = crypto::token()?;
    sqlx::query("INSERT INTO sessions (token_hash, user_id, csrf) VALUES ($1, $2, $3)")
        .bind(crypto::hash(&token))
        .bind(user_id)
        .bind(crypto::token()?)
        .execute(&app.db)
        .await?;
    Ok(token)
}

fn oidc(app: &App) -> Result<&Oidc> {
    match &app.config.auth {
        AuthMode::Oidc(o) => Ok(o),
        AuthMode::Dev => Err(ApiError::NotFound),
    }
}

async fn metadata(app: &App, cfg: &Oidc) -> Result<CoreProviderMetadata> {
    app.oidc_metadata
        .get_or_try_init(|| async {
            let issuer = IssuerUrl::new(cfg.issuer.clone()).map_err(anyhow::Error::from)?;
            CoreProviderMetadata::discover_async(issuer, &app.oidc_http).await.map_err(|e| {
                tracing::error!(error = %e, "OIDC discovery failed");
                ApiError::Unavailable("The sign-in service is not reachable. Try again shortly.".into())
            })
        })
        .await
        .cloned()
}

macro_rules! oidc_client {
    ($app:expr, $cfg:expr) => {
        CoreClient::from_provider_metadata(
            metadata($app, $cfg).await?,
            ClientId::new($cfg.client_id.clone()),
            Some(ClientSecret::new($cfg.client_secret.clone())),
        )
        .set_redirect_uri(
            RedirectUrl::new(format!("{}/auth/callback", $app.config.base_url)).map_err(anyhow::Error::from)?,
        )
    };
}

pub async fn login(State(app): State<App>) -> Result<Response> {
    if matches!(app.config.auth, AuthMode::Dev) {
        return Ok(Redirect::to("/auth/dev-login?user=developer").into_response());
    }
    let cfg = oidc(&app)?;
    let client = oidc_client!(&app, cfg);
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, state, nonce) = client
        .authorize_url(CoreAuthenticationFlow::AuthorizationCode, CsrfToken::new_random, Nonce::new_random)
        .add_scope(Scope::new("profile".into()))
        .set_pkce_challenge(challenge)
        .url();
    sqlx::query("DELETE FROM login_states WHERE created_at < now() - interval '10 minutes'")
        .execute(&app.db)
        .await?;
    sqlx::query("INSERT INTO login_states (state, nonce, verifier) VALUES ($1, $2, $3)")
        .bind(state.secret())
        .bind(nonce.secret())
        .bind(verifier.secret())
        .execute(&app.db)
        .await?;
    Ok(([(header::SET_COOKIE, set_cookie(LOGIN_COOKIE, state.secret(), 600))], Redirect::to(url.as_str()))
        .into_response())
}

#[derive(Deserialize)]
pub struct Callback {
    code: Option<String>,
    state: Option<String>,
}

/// Roles from the access token. It came straight from the token endpoint over
/// TLS, so its payload is read without a second signature check.
fn has_role(access_token: &str, client_id: &str, role: &str) -> bool {
    let claims: serde_json::Value = access_token
        .split('.')
        .nth(1)
        .and_then(|p| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(p.trim_end_matches('=')).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    [&claims["resource_access"][client_id]["roles"], &claims["realm_access"]["roles"], &claims["roles"]]
        .iter()
        .any(|list| list.as_array().is_some_and(|a| a.iter().any(|r| r.as_str() == Some(role))))
}

pub async fn callback(State(app): State<App>, headers: HeaderMap, Query(q): Query<Callback>) -> Result<Response> {
    let failed = || ApiError::Forbidden("Sign-in failed. Open the start page and try again.".into());
    let cfg = oidc(&app)?;
    let (Some(code), Some(state)) = (q.code, q.state) else { return Err(failed()) };
    if cookie(&headers, LOGIN_COOKIE) != Some(state.as_str()) {
        return Err(failed());
    }
    let row: Option<(String, String)> = sqlx::query_as(
        "DELETE FROM login_states WHERE state = $1 AND created_at > now() - interval '10 minutes' \
         RETURNING nonce, verifier",
    )
    .bind(&state)
    .fetch_optional(&app.db)
    .await?;
    let (nonce, verifier) = row.ok_or_else(failed)?;
    let client = oidc_client!(&app, cfg);
    let tokens = client
        .exchange_code(AuthorizationCode::new(code))
        .map_err(anyhow::Error::from)?
        .set_pkce_verifier(PkceCodeVerifier::new(verifier))
        .request_async(&app.oidc_http)
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, "code exchange failed");
            failed()
        })?;
    let id_token = tokens.id_token().ok_or_else(failed)?;
    let claims = id_token.claims(&client.id_token_verifier(), &Nonce::new(nonce)).map_err(|e| {
        tracing::warn!(error = %e, "ID token rejected");
        failed()
    })?;
    if !has_role(tokens.access_token().secret(), &cfg.client_id, &cfg.required_role) {
        tracing::warn!(subject = %claims.subject().as_str(), "sign-in without the required role");
        return Err(ApiError::Forbidden(format!(
            "Your account does not have the '{}' role. Ask an administrator to assign it.",
            cfg.required_role
        )));
    }
    let name = claims
        .preferred_username()
        .map(|n| n.as_str().to_string())
        .unwrap_or_else(|| claims.subject().as_str().to_string());
    let token = start_session(&app, claims.subject().as_str(), &name).await?;
    tracing::info!(user = %name, "signed in");
    Ok((
        axum::response::AppendHeaders([
            (header::SET_COOKIE, set_cookie(SESSION_COOKIE, &token, 12 * 3600)),
            (header::SET_COOKIE, set_cookie(LOGIN_COOKIE, "", 0)),
        ]),
        Redirect::to("/"),
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct DevLogin {
    user: String,
}

pub async fn dev_login(State(app): State<App>, Query(q): Query<DevLogin>) -> Result<Response> {
    if !matches!(app.config.auth, AuthMode::Dev) {
        return Err(ApiError::NotFound);
    }
    let token = start_session(&app, &format!("dev:{}", q.user), &q.user).await?;
    Ok(([(header::SET_COOKIE, set_cookie(SESSION_COOKIE, &token, 12 * 3600))], Redirect::to("/")).into_response())
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct Me {
    pub name: String,
    pub csrf: String,
}

pub async fn me(session: Session) -> Json<Me> {
    Json(Me { name: session.name, csrf: session.csrf })
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct Logout {
    /// Where the browser goes to end the identity provider session too.
    pub redirect: String,
}

pub async fn logout(State(app): State<App>, session: Session) -> Result<Response> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = $1").bind(&session.token_hash).execute(&app.db).await?;
    let redirect = match &app.config.auth {
        // Keycloak's end-session endpoint.
        AuthMode::Oidc(o) => format!(
            "{}/protocol/openid-connect/logout?client_id={}&post_logout_redirect_uri={}",
            o.issuer.trim_end_matches('/'),
            de_core::intune::urlencode(&o.client_id),
            de_core::intune::urlencode(&app.config.base_url),
        ),
        AuthMode::Dev => "/".into(),
    };
    Ok(([(header::SET_COOKIE, set_cookie(SESSION_COOKIE, "", 0))], Json(Logout { redirect })).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_is_required() {
        let jwt = |claims: &str| {
            format!("x.{}.y", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(claims))
        };
        let ok = jwt(r#"{"resource_access":{"app":{"roles":["deployment-editor"]}}}"#);
        assert!(has_role(&ok, "app", "deployment-editor"));
        assert!(!has_role(&ok, "other", "deployment-editor"));
        assert!(!has_role(&jwt("{}"), "app", "deployment-editor"));
        assert!(!has_role("garbage", "app", "deployment-editor"));
    }
}
