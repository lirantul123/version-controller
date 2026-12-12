use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct User {
    pub username: String,
    pub password_hash: String,
    pub role: UserRole,
    pub created_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum UserRole {
    Admin,
    Member,
    Guest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthStore {
    pub users: HashMap<String, User>,
    pub sessions: HashMap<String, String>, // session_token -> username
}

impl AuthStore {
    pub fn load(path: &Path) -> std::io::Result<Self> {
        if !path.exists() {
            return Ok(AuthStore {
                users: HashMap::new(),
                sessions: HashMap::new(),
            });
        }
        let data = fs::read_to_string(path)?;
        serde_json::from_str(&data).map_err(|e| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, format!("invalid auth store: {}", e))
        })
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let data = serde_json::to_string_pretty(self).map_err(|e| {
            std::io::Error::new(std::io::ErrorKind::Other, format!("serialize error: {}", e))
        })?;
        fs::write(path, data)?;
        Ok(())
    }

    pub fn register(&mut self, username: &str, password: &str, role: UserRole) -> std::io::Result<()> {
        if self.users.contains_key(username) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("user {} already exists", username),
            ));
        }
        let password_hash = hash_password(password);
        let user = User {
            username: username.to_string(),
            password_hash,
            role,
            created_at: current_time(),
        };
        self.users.insert(username.to_string(), user);
        Ok(())
    }

    pub fn authenticate(&self, username: &str, password: &str) -> bool {
        match self.users.get(username) {
            Some(user) => user.password_hash == hash_password(password),
            None => false,
        }
    }

    pub fn create_session(&mut self, username: &str) -> String {
        let token = format!("{:x}", current_time() ^ (username.len() as u64));
        self.sessions.insert(token.clone(), username.to_string());
        token
    }

    pub fn validate_session(&self, token: &str) -> Option<&str> {
        self.sessions.get(token).map(|s| s.as_str())
    }

    pub fn user_exists(&self, username: &str) -> bool {
        self.users.contains_key(username)
    }

    pub fn list_users(&self) -> Vec<&User> {
        let mut users: Vec<&User> = self.users.values().collect();
        users.sort_by(|a, b| a.username.cmp(&b.username));
        users
    }
}

fn hash_password(password: &str) -> String {
    use crate::core::hash::sha256;
    sha256(password.as_bytes())
}

fn current_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn data_dir() -> std::io::Result<std::path::PathBuf> {
    let dir = std::env::current_dir()?.join("data");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn auth_path() -> std::io::Result<std::path::PathBuf> {
    Ok(data_dir()?.join("users.json"))
}
