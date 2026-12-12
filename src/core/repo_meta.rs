use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RepoMeta {
    pub name: String,
    pub owner: String,
    pub path: String,
    pub description: String,
    pub created_at: u64,
    pub permissions: RepoPermissions,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RepoPermissions {
    pub public: bool,
    pub read_users: Vec<String>,
    pub write_users: Vec<String>,
    pub admin_users: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RepoStore {
    pub repos: HashMap<String, RepoMeta>,
}

impl RepoStore {
    pub fn load(path: &Path) -> std::io::Result<Self> {
        if !path.exists() {
            return Ok(RepoStore { repos: HashMap::new() });
        }
        let data = fs::read_to_string(path)?;
        serde_json::from_str(&data).map_err(|e| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, format!("invalid repo store: {}", e))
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

    pub fn create(
        &mut self,
        name: &str,
        owner: &str,
        path: &str,
        description: &str,
    ) -> std::io::Result<()> {
        if self.repos.contains_key(name) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("repository {} already exists", name),
            ));
        }
        let repo = RepoMeta {
            name: name.to_string(),
            owner: owner.to_string(),
            path: path.to_string(),
            description: description.to_string(),
            created_at: current_time(),
            permissions: RepoPermissions {
                public: true,
                read_users: vec![owner.to_string()],
                write_users: vec![owner.to_string()],
                admin_users: vec![owner.to_string()],
            },
        };
        self.repos.insert(name.to_string(), repo);
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&RepoMeta> {
        self.repos.get(name)
    }

    pub fn list(&self) -> Vec<&RepoMeta> {
        let mut repos: Vec<&RepoMeta> = self.repos.values().collect();
        repos.sort_by(|a, b| a.name.cmp(&b.name));
        repos
    }

    pub fn can_read(&self, repo_name: &str, username: &str) -> bool {
        match self.repos.get(repo_name) {
            Some(repo) => {
                if repo.permissions.public {
                    return true;
                }
                repo.permissions.read_users.contains(&username.to_string())
                    || repo.permissions.admin_users.contains(&username.to_string())
            }
            None => false,
        }
    }

    pub fn can_write(&self, repo_name: &str, username: &str) -> bool {
        match self.repos.get(repo_name) {
            Some(repo) => {
                repo.permissions.write_users.contains(&username.to_string())
                    || repo.permissions.admin_users.contains(&username.to_string())
            }
            None => false,
        }
    }

    pub fn can_admin(&self, repo_name: &str, username: &str) -> bool {
        match self.repos.get(repo_name) {
            Some(repo) => repo.permissions.admin_users.contains(&username.to_string()),
            None => false,
        }
    }
}

fn current_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn repo_store_path() -> std::io::Result<std::path::PathBuf> {
    let dir = std::env::current_dir()?.join("data");
    fs::create_dir_all(&dir)?;
    Ok(dir.join("repos.json"))
}

pub fn server_repos_dir() -> std::io::Result<std::path::PathBuf> {
    let dir = std::env::current_dir()?.join("data").join("repos");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}
