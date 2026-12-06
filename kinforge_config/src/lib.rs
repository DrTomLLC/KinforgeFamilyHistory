use kinforge_core::KinforgeError;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The application configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Path to the SQLite database file.
    pub database_path: PathBuf,
    /// Directory to write exported files. Defaults to current directory.
    pub default_export_dir: Option<PathBuf>,
    /// Create a timestamped backup on every open.
    pub backup_on_open: bool,
    /// Maximum number of backup files to keep.
    pub max_backups: u32,
    /// Desktop automatic backups of changed data; zero disables periodic backup.
    #[serde(default = "default_backup_minutes")]
    pub automatic_backup_minutes: u32,
    #[serde(default = "default_backup_on_close")]
    pub backup_on_close: bool,
    /// Optional independent backup directory. Live SQLite must remain on local storage.
    pub secondary_backup_dir: Option<PathBuf>,
    /// Log level: "error", "warn", "info", "debug", "trace"
    pub log_level: String,
}

fn default_backup_minutes() -> u32 {
    15
}
fn default_backup_on_close() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            database_path: default_database_path(),
            default_export_dir: None,
            backup_on_open: true,
            max_backups: 10,
            automatic_backup_minutes: 15,
            backup_on_close: true,
            secondary_backup_dir: None,
            log_level: "warn".to_string(),
        }
    }
}

/// Editable backup policy, intentionally excluding the active database path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupPolicy {
    pub backup_on_open: bool,
    pub backup_on_close: bool,
    pub automatic_backup_minutes: u32,
    pub max_backups: u32,
    pub secondary_backup_dir: Option<PathBuf>,
}
impl BackupPolicy {
    pub fn from_config(cfg: &Config) -> Self {
        Self {
            backup_on_open: cfg.backup_on_open,
            backup_on_close: cfg.backup_on_close,
            automatic_backup_minutes: cfg.automatic_backup_minutes,
            max_backups: cfg.max_backups,
            secondary_backup_dir: cfg.secondary_backup_dir.clone(),
        }
    }
    pub fn apply(&self, cfg: &mut Config) {
        cfg.backup_on_open = self.backup_on_open;
        cfg.backup_on_close = self.backup_on_close;
        cfg.automatic_backup_minutes = self.automatic_backup_minutes;
        cfg.max_backups = self.max_backups;
        cfg.secondary_backup_dir = self.secondary_backup_dir.clone();
    }
    pub fn reduces_protection(&self, previous: &Self) -> bool {
        (previous.backup_on_open && !self.backup_on_open)
            || (previous.backup_on_close && !self.backup_on_close)
            || (previous.automatic_backup_minutes > 0
                && (self.automatic_backup_minutes == 0
                    || self.automatic_backup_minutes > previous.automatic_backup_minutes))
            || self.max_backups < previous.max_backups
            || (previous.secondary_backup_dir.is_some() && self.secondary_backup_dir.is_none())
    }
}
impl Config {
    /// Load configuration from a TOML file.
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self, KinforgeError> {
        let text = std::fs::read_to_string(path)?;
        let config: Self =
            toml::from_str(&text).map_err(|e| KinforgeError::Config(e.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), KinforgeError> {
        if self.database_path.as_os_str().is_empty() || self.database_path.file_name().is_none() {
            return Err(KinforgeError::Config(
                "A database filename is required".into(),
            ));
        }
        if self.max_backups == 0 {
            return Err(KinforgeError::Config(
                "Retain at least one ordinary backup".into(),
            ));
        }
        if self
            .secondary_backup_dir
            .as_ref()
            .is_some_and(|p| p.as_os_str().is_empty())
        {
            return Err(KinforgeError::Config(
                "Secondary backup directory cannot be empty".into(),
            ));
        }
        Ok(())
    }

    /// Write a complete configuration beside the destination, flush it, and
    /// replace atomically. Failure never truncates the previous configuration.
    pub fn save<P: AsRef<Path>>(&self, path: P) -> Result<(), KinforgeError> {
        self.save_inner(path.as_ref(), None)
    }

    /// Compare the complete previously loaded configuration under the same
    /// lock as replacement. None means the file must still be absent.
    pub fn save_checked<P: AsRef<Path>>(
        &self,
        path: P,
        expected: Option<&Self>,
    ) -> Result<(), KinforgeError> {
        self.save_inner(path.as_ref(), Some(expected))
    }
    pub fn load_optional<P: AsRef<Path>>(path: P) -> Result<Option<Self>, KinforgeError> {
        let path = path.as_ref();
        match std::fs::symlink_metadata(path) {
            Ok(m) if m.is_file() && !m.file_type().is_symlink() => Self::load(path).map(Some),
            Ok(_) => Err(KinforgeError::Config(
                "Configuration must be a regular file".into(),
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn save_inner(
        &self,
        path: &Path,
        expected: Option<Option<&Self>>,
    ) -> Result<(), KinforgeError> {
        use std::{
            fs,
            io::Write,
            sync::atomic::{AtomicU64, Ordering},
        };
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        self.validate()?;
        let text =
            toml::to_string_pretty(self).map_err(|e| KinforgeError::Config(e.to_string()))?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let lock_name = {
            let mut name = path.as_os_str().to_os_string();
            name.push(".lock");
            PathBuf::from(name)
        };
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_name)?;
        lock.try_lock()
            .map_err(|e| KinforgeError::Config(format!("Configuration is busy: {e}")))?;
        match fs::symlink_metadata(path) {
            Ok(m) if !m.is_file() || m.file_type().is_symlink() => {
                return Err(KinforgeError::Config(
                    "Configuration destination must be a regular file".into(),
                ))
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        if let Some(expected) = expected {
            if Self::load_optional(path)?.as_ref() != expected {
                return Err(KinforgeError::Config(
                    "Configuration changed since editing began; reload before saving".into(),
                ));
            }
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| KinforgeError::Config(e.to_string()))?
            .as_nanos();
        let stage = parent.join(format!(
            ".kinforge-config-{}-{nonce}-{}.part",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&stage)?;
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let staged = Cleanup(stage);
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&staged.0, path)?;
        #[cfg(unix)]
        fs::File::open(parent)?.sync_all()?;
        Ok(())
    }

    /// Load from the user config file, or return defaults if no file exists.
    /// Fail closed when an existing configuration cannot be read. Do not silently
    /// select an unrelated default database if a user's configuration is damaged.
    pub fn load_user() -> Result<Self, KinforgeError> {
        match user_config_file() {
            Some(path) if path.try_exists()? => Self::load(path),
            _ => Ok(Self::default()),
        }
    }

    pub fn load_or_default() -> Self {
        if let Some(path) = user_config_file() {
            if path.exists() {
                match Self::load(&path) {
                    Ok(cfg) => return cfg,
                    Err(e) => {
                        eprintln!("Warning: failed to read config {:?}: {}", path, e);
                    }
                }
            }
        }
        Self::default()
    }

    /// Return the path of the default config file location.
    pub fn default_config_path() -> Option<PathBuf> {
        user_config_file()
    }

    /// Return the data directory where the default database lives.
    pub fn data_dir() -> PathBuf {
        kinforge_data_dir()
    }
}

/// `~/.local/share/kinforge/kinforge.db` (Linux/macOS)
/// or `%APPDATA%\kinforge\kinforge.db` (Windows)
fn default_database_path() -> PathBuf {
    kinforge_data_dir().join("kinforge.db")
}

fn kinforge_data_dir() -> PathBuf {
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("Kinforge");
    }
    // Prefer XDG_DATA_HOME, then fall back to ~/.local/share
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join("kinforge");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("kinforge");
    }
    // Last resort: current directory
    PathBuf::from(".")
}

/// `~/.config/kinforge/config.toml`
fn user_config_file() -> Option<PathBuf> {
    #[cfg(windows)]
    if let Some(roaming) = std::env::var_os("APPDATA") {
        return Some(PathBuf::from(roaming).join("Kinforge").join("config.toml"));
    }
    // Prefer XDG_CONFIG_HOME
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(xdg).join("kinforge").join("config.toml"));
    }
    std::env::var("HOME").ok().map(|home| {
        PathBuf::from(home)
            .join(".config")
            .join("kinforge")
            .join("config.toml")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let cfg = Config::default();
        assert!(cfg.backup_on_open);
        assert_eq!(cfg.max_backups, 10);
        assert_eq!(cfg.log_level, "warn");
        assert!(cfg.database_path.ends_with("kinforge.db"));
    }

    #[test]
    fn test_roundtrip() {
        let cfg = Config::default();
        let dir = std::env::temp_dir().join("kinforge_config_test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        cfg.save(&path).unwrap();
        let loaded = Config::load(&path).unwrap();
        assert_eq!(loaded.database_path, cfg.database_path);
        assert_eq!(loaded.max_backups, cfg.max_backups);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_config_gains_backup_defaults_without_changing_database() {
        let cfg:Config=toml::from_str("database_path = 'existing.db'\nbackup_on_open = false\nmax_backups = 3\nlog_level = 'warn'").unwrap();
        assert_eq!(cfg.database_path, PathBuf::from("existing.db"));
        assert!(!cfg.backup_on_open);
        assert_eq!(cfg.max_backups, 3);
        assert_eq!(cfg.automatic_backup_minutes, 15);
        assert!(cfg.backup_on_close);
        assert!(cfg.secondary_backup_dir.is_none());
    }

    #[test]
    fn invalid_config_and_locked_save_preserve_previous_bytes() {
        let dir = std::env::temp_dir().join(format!("kf-config-atomic-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut cfg = Config::default();
        cfg.save(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        cfg.max_backups = 0;
        assert!(cfg.save(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        cfg.max_backups = 3;
        let lock = std::fs::OpenOptions::new()
            .write(true)
            .read(true)
            .open(dir.join("config.toml.lock"))
            .unwrap();
        lock.try_lock().unwrap();
        assert!(cfg.save(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        drop(lock);
        cfg.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap().max_backups, 3);
        std::fs::write(&path, "").unwrap();
        assert!(Config::load(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn checked_save_rejects_external_changes_and_creation_races() {
        let dir = std::env::temp_dir().join(format!("kf-config-checked-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let path = dir.join("config.toml");
        let before = Config {
            database_path: dir.join("original.db"),
            ..Default::default()
        };
        before.save_checked(&path, None).unwrap();
        let mut changed = before.clone();
        changed.log_level = "debug".into();
        changed.save_checked(&path, Some(&before)).unwrap();
        let mut stale = before.clone();
        stale.max_backups = 2;
        let bytes = std::fs::read(&path).unwrap();
        assert!(stale.save_checked(&path, Some(&before)).is_err());
        assert!(stale.save_checked(&path, None).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let mut policy = BackupPolicy::from_config(&changed);
        policy.max_backups = 2;
        policy.backup_on_close = false;
        assert!(policy.reduces_protection(&BackupPolicy::from_config(&changed)));
        policy.apply(&mut changed);
        assert_eq!(changed.database_path, before.database_path);
        assert_eq!(changed.log_level, "debug");
        changed
            .save_checked(&path, Config::load_optional(&path).unwrap().as_ref())
            .unwrap();
        assert_eq!(Config::load(&path).unwrap(), changed);
    }
}
