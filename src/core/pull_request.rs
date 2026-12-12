use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PullRequest {
    pub id: u64,
    pub title: String,
    pub description: String,
    pub source_branch: String,
    pub target_branch: String,
    pub source_commit: String,
    pub target_commit: String,
    pub author: String,
    pub status: PRStatus,
    pub created_at: u64,
    pub updated_at: u64,
    pub reviews: Vec<PRReview>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum PRStatus {
    Open,
    Merged,
    Closed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PRReview {
    pub reviewer: String,
    pub comment: String,
    pub approved: bool,
    pub created_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PRStore {
    pub prs: HashMap<u64, PullRequest>,
    pub next_id: u64,
}

impl PRStore {
    pub fn load(path: &Path) -> std::io::Result<Self> {
        if !path.exists() {
            return Ok(PRStore {
                prs: HashMap::new(),
                next_id: 1,
            });
        }
        let data = fs::read_to_string(path)?;
        serde_json::from_str(&data).map_err(|e| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, format!("invalid PR store: {}", e))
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
        title: &str,
        description: &str,
        source_branch: &str,
        target_branch: &str,
        source_commit: &str,
        target_commit: &str,
        author: &str,
    ) -> std::io::Result<u64> {
        let id = self.next_id;
        let pr = PullRequest {
            id,
            title: title.to_string(),
            description: description.to_string(),
            source_branch: source_branch.to_string(),
            target_branch: target_branch.to_string(),
            source_commit: source_commit.to_string(),
            target_commit: target_commit.to_string(),
            author: author.to_string(),
            status: PRStatus::Open,
            created_at: current_time(),
            updated_at: current_time(),
            reviews: Vec::new(),
        };
        self.next_id += 1;
        self.prs.insert(id, pr);
        Ok(id)
    }

    pub fn list(&self) -> Vec<&PullRequest> {
        let mut prs: Vec<&PullRequest> = self.prs.values().collect();
        prs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        prs
    }

    pub fn get(&self, id: u64) -> Option<&PullRequest> {
        self.prs.get(&id)
    }

    pub fn add_review(&mut self, id: u64, reviewer: &str, comment: &str, approved: bool) -> std::io::Result<()> {
        match self.prs.get_mut(&id) {
            Some(pr) => {
                pr.reviews.push(PRReview {
                    reviewer: reviewer.to_string(),
                    comment: comment.to_string(),
                    approved,
                    created_at: current_time(),
                });
                pr.updated_at = current_time();
                Ok(())
            }
            None => Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("pull request {} not found", id),
            )),
        }
    }

    pub fn merge(&mut self, id: u64) -> std::io::Result<()> {
        match self.prs.get_mut(&id) {
            Some(pr) => {
                pr.status = PRStatus::Merged;
                pr.updated_at = current_time();
                Ok(())
            }
            None => Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("pull request {} not found", id),
            )),
        }
    }

    pub fn close(&mut self, id: u64) -> std::io::Result<()> {
        match self.prs.get_mut(&id) {
            Some(pr) => {
                pr.status = PRStatus::Closed;
                pr.updated_at = current_time();
                Ok(())
            }
            None => Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("pull request {} not found", id),
            )),
        }
    }
}

fn current_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn pr_store_path() -> std::io::Result<std::path::PathBuf> {
    let dir = std::env::current_dir()?.join("data");
    fs::create_dir_all(&dir)?;
    Ok(dir.join("pull_requests.json"))
}
