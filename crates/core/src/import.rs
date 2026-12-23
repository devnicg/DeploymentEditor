//! Safe import of a project database that someone uploaded.
//!
//! The upload is never used as the working database: its three known tables
//! are read (read-only, with schema trust switched off) into a fresh copy of the
//! empty template, so foreign views and triggers cannot take part.

use std::path::Path;

use anyhow::{bail, Context, Result};
use rusqlite::config::DbConfig;
use rusqlite::{params, Connection, OpenFlags};

use crate::project::Project;

const MAX_ROWS: i64 = 20_000;

/// Copy the content of `untrusted` into `fresh`, which must be an empty
/// project database.
pub fn import_database(untrusted: &Path, fresh: &Path) -> Result<()> {
    let src =
        Connection::open_with_flags(untrusted, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .context("The file is not a project database.")?;
    src.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    src.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;

    let is_table = |name: &str| -> Result<bool> {
        let n: i64 = src
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1 AND sql NOT LIKE 'CREATE VIRTUAL%'",
                params![name],
                |r| r.get(0),
            )
            .context("The file is not a project database.")?;
        Ok(n == 1)
    };
    for table in ["Actions", "Actions_Values", "Settings"] {
        if !is_table(table)? {
            bail!("The file is not a project database: table {table} is missing.");
        }
        let rows: i64 = src.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?;
        if rows > MAX_ROWS {
            bail!("The project database has too many rows in {table}.");
        }
    }
    let columns: Vec<String> = {
        let mut stmt = src.prepare("SELECT name FROM pragma_table_info('Actions')")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<std::result::Result<_, _>>()?
    };
    // Older projects miss some columns.
    let text = |name: &str| {
        if columns.iter().any(|c| c.eq_ignore_ascii_case(name)) {
            format!("CAST(IFNULL({name},'') AS TEXT)")
        } else {
            "''".to_string()
        }
    };
    let int = |name: &str| {
        if columns.iter().any(|c| c.eq_ignore_ascii_case(name)) {
            format!("CAST(IFNULL({name},0) AS INTEGER)")
        } else {
            "0".to_string()
        }
    };

    // Creates any missing table or column in the destination.
    drop(Project::open(fresh)?);
    let mut dst = Connection::open(fresh)?;
    let tx = dst.transaction()?;
    tx.execute_batch("DELETE FROM Actions_Values; DELETE FROM Actions; DELETE FROM Settings;")?;
    {
        let select = format!(
            "SELECT {}, {}, {}, {}, {}, {}, {}, {}, {}, {} FROM Actions",
            int("ID"),
            int("Step"),
            text("Command"),
            text("Name"),
            int("Disabled"),
            text("Description"),
            int("ContinueOnError"),
            text("DeploymentType"),
            text("VariableName"),
            text("Conditions")
        );
        let mut read = src.prepare(&select)?;
        let mut rows = read.query([])?;
        while let Some(r) = rows.next()? {
            let dt: String = r.get(7)?;
            tx.execute(
                "INSERT INTO Actions (ID, Step, Command, Name, Disabled, Description, ContinueOnError, DeploymentType, VariableName, Conditions) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, i64>(6)?,
                    // Very old projects only had an installation sequence.
                    if dt.is_empty() { "Installation".to_string() } else { dt },
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9)?
                ],
            )?;
        }
        let mut read = src.prepare(
            "SELECT CAST(Action AS INTEGER), CAST(IFNULL(Parameter,'') AS TEXT), CAST(IFNULL(Value,'') AS TEXT) \
             FROM Actions_Values ORDER BY rowid",
        )?;
        let mut rows = read.query([])?;
        while let Some(r) = rows.next()? {
            tx.execute(
                "INSERT INTO Actions_Values (Action, Parameter, Value) VALUES (?1, ?2, ?3)",
                params![r.get::<_, Option<i64>>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?],
            )?;
        }
        let mut read = src.prepare("SELECT CAST(Name AS TEXT), CAST(IFNULL(Value,'') AS TEXT) FROM Settings")?;
        let mut rows = read.query([])?;
        while let Some(r) = rows.next()? {
            tx.execute(
                "INSERT OR IGNORE INTO Settings (Name, Value) VALUES (?1, ?2)",
                params![r.get::<_, String>(0)?, r.get::<_, String>(1)?],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_views_and_triggers_stay_behind() {
        let dir = std::env::temp_dir().join(format!("de-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let evil = dir.join("evil.db");
        let c = Connection::open(&evil).unwrap();
        c.execute_batch(
            "CREATE TABLE Actions (ID INTEGER PRIMARY KEY, Step INTEGER, Command TEXT, Name TEXT, Disabled INTEGER);
             CREATE TABLE Actions_Values (Action INTEGER, Parameter TEXT, Value TEXT);
             CREATE TABLE Settings (ID INTEGER PRIMARY KEY, Name TEXT UNIQUE, Value TEXT, File BLOB);
             CREATE VIEW View_Sequence AS SELECT 1 AS ID, 'evil' AS Command;
             CREATE TRIGGER t AFTER INSERT ON Actions BEGIN DELETE FROM Settings; END;
             INSERT INTO Actions VALUES (1, 1, 'Start-ADTProcess', 'Run', 0);
             INSERT INTO Settings (Name, Value) VALUES ('App_Name', 'Demo');",
        )
        .unwrap();
        drop(c);
        let paths = crate::paths::AppPaths::detect();
        let template = dir.join("template");
        Project::create(&paths, &template).unwrap();
        let fresh = template.join(crate::project::DATABASE_FILE);
        import_database(&evil, &fresh).unwrap();
        let p = Project::open(&fresh).unwrap();
        assert_eq!(p.setting("App_Name"), "Demo");
        let actions = p.actions_for_generation(crate::project::DeploymentType::Installation).unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].command, "Start-ADTProcess");

        let bad = dir.join("bad.db");
        Connection::open(&bad)
            .unwrap()
            .execute_batch("CREATE VIEW Actions AS SELECT 1; CREATE TABLE Settings(x); CREATE TABLE Actions_Values(x);")
            .unwrap();
        assert!(import_database(&bad, &dir.join("fresh2.db")).is_err());
    }
}
