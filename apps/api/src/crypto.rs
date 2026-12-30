//! Random tokens, hashing and encryption of stored secrets.

use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use anyhow::{anyhow, Result};
use base64::Engine;
use sha2::{Digest, Sha256};

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|e| anyhow!("no randomness: {e}"))?;
    Ok(buf)
}

pub fn token() -> Result<String> {
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random::<32>()?))
}

pub fn hash(value: &str) -> Vec<u8> {
    Sha256::digest(value.as_bytes()).to_vec()
}

/// Returns `(nonce, ciphertext)`.
pub fn encrypt(key: &[u8; 32], plain: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| anyhow!("bad key"))?;
    let nonce = random::<12>()?;
    let data = cipher.encrypt(&Nonce::from(nonce), plain).map_err(|_| anyhow!("encryption failed"))?;
    Ok((nonce.to_vec(), data))
}

pub fn decrypt(key: &[u8; 32], nonce: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| anyhow!("bad key"))?;
    let nonce: [u8; 12] = nonce.try_into()?;
    cipher.decrypt(&Nonce::from(nonce), data).map_err(|_| anyhow!("decryption failed"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn secrets_round_trip_and_detect_tampering() {
        let key = [7u8; 32];
        let (nonce, mut data) = super::encrypt(&key, b"client-secret").unwrap();
        assert_eq!(super::decrypt(&key, &nonce, &data).unwrap(), b"client-secret");
        data[0] ^= 1;
        assert!(super::decrypt(&key, &nonce, &data).is_err());
    }
}
