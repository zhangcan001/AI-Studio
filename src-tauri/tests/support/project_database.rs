//! Own a real per-case migrated SQLite database and its temporary directory.
//! Domain fixtures still seed their own data; no global pool or cached database.
use ai_studio_lib::infrastructure::database::initialize;
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use tempfile::{tempdir, TempDir};

pub struct ProjectDatabase {
    pub pool: SqlitePool,
    directory: TempDir,
    database_name: &'static str,
}

impl ProjectDatabase {
    pub async fn new(database_name: &'static str) -> Self {
        assert_eq!(Path::new(database_name).file_name().unwrap(), database_name);
        let directory = tempdir().expect("isolated project database directory");
        let pool = initialize(&directory.path().join(database_name))
            .await
            .expect("real migrations must succeed");
        Self {
            pool,
            directory,
            database_name,
        }
    }

    #[allow(dead_code)]
    pub async fn with_prefix(database_name: &'static str, through: i64) -> Self {
        assert_eq!(Path::new(database_name).file_name().unwrap(), database_name);
        let directory = tempdir().expect("historical test database");
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(directory.path().join(database_name))
                    .create_if_missing(true)
                    .foreign_keys(true),
            )
            .await
            .expect("isolated historical pool");
        let migrations: Vec<_> = sqlx::migrate!()
            .iter()
            .take_while(|m| m.version <= through)
            .cloned()
            .collect();
        assert_eq!(migrations.last().map(|m| m.version), Some(through));
        sqlx::migrate::Migrator {
            migrations: std::borrow::Cow::Owned(migrations),
            ..sqlx::migrate::Migrator::DEFAULT
        }
        .run(&pool)
        .await
        .expect("authentic historical prefix");
        Self {
            pool,
            directory,
            database_name,
        }
    }

    pub fn path(&self) -> &Path {
        self.directory.path()
    }

    #[allow(dead_code)] // Explicit teardown/reopen is used by fixture self-tests.
    pub fn database_path(&self) -> PathBuf {
        self.path().join(self.database_name)
    }

    #[allow(dead_code)]
    pub async fn close(self) {
        let Self {
            pool, directory, ..
        } = self;
        pool.close().await;
        drop(pool);
        // TempDir::drop deliberately discards cleanup errors. Explicit close
        // reports a real filesystem failure instead of an unexplained exists().
        directory
            .close()
            .expect("closed project database directory must be removed");
    }
}
