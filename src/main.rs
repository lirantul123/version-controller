mod core;

use core::auth::{AuthStore, UserRole};
use core::lock::Lock;
use core::object::{Object, read_object, write_object};
use core::pull_request::PRStore;
use core::remote::{add_remote, get_remote, list_remotes, remove_remote, RefInfo, RefUpdate};
use core::repo_meta::RepoStore;
use core::repo;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::Path;

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("help");
    let cwd = env::current_dir().unwrap();

    if cmd == "help" || cmd == "-h" || cmd == "--help" {
        print_help();
        return;
    }

    let result = match cmd {
        "init" => repo::init(&cwd).map(|()| "Initialized empty VC repository".to_string()),
        "add" => cmd_add(&cwd),
        "commit" => cmd_commit(&args, &cwd),
        "log" => cmd_log(&cwd),
        "status" => cmd_status(&cwd),
        "branch" => cmd_branch(&args, &cwd),
        "checkout" => cmd_checkout(&args, &cwd),
        "tag" => cmd_tag(&args, &cwd),
        "diff" => cmd_diff(&cwd),
        "merge" => cmd_merge(&args, &cwd),
        "fsck" => cmd_fsck(&cwd),
        "show" => cmd_show(&args, &cwd),
        "remove" | "rm" | "r" => cmd_remove(&args, &cwd),
        "remote" => cmd_remote(&args, &cwd),
        "fetch" => {
            let remote = args.get(2).cloned().unwrap_or_default();
            cmd_fetch(&cwd, &remote).await
        }
        "push" => {
            let remote = args.get(2).cloned().unwrap_or_default();
            let branch = args.get(3).cloned().unwrap_or_default();
            cmd_push(&cwd, &remote, &branch).await
        }
        "pull" => {
            let remote = args.get(2).cloned().unwrap_or_default();
            let branch = args.get(3).cloned().unwrap_or_default();
            cmd_pull(&cwd, &remote, &branch).await
        }
        "clone" => {
            let url = args.get(2).cloned().unwrap_or_default();
            let dir = args.get(3).cloned();
            cmd_clone(&url, dir.as_deref()).await
        }
        "serve" => {
            let port = args.get(2).cloned().unwrap_or_else(|| "8080".to_string());
            cmd_serve(port).await;
            return;
        }
        "user" => cmd_user(&args),
        "repo" => cmd_repo(&args),
        "pr" => cmd_pr(&args),
        _ => {
            print_help();
            std::process::exit(1);
        }
    };

    match result {
        Ok(msg) => println!("{}", msg),
        Err(e) => eprintln!("error: {}", e),
    }
}

fn cmd_add(root: &Path) -> std::io::Result<String> {
    let _lock = Lock::acquire(root)?;
    let mut entries = Vec::new();
    for e in walkdir(root) {
        if e.to_string_lossy().contains("/.rev/") { continue; }
        let rel = e.strip_prefix(root).unwrap().to_string_lossy().to_string();
        let data = fs::read(&e)?;
        let h = write_object(root, &Object::Blob(data))?;
        entries.push(("100644".to_string(), rel, h));
    }
    let th = write_object(root, &Object::Tree(entries))?;
    fs::write(root.join(".rev").join("index"), &th)?;
    Ok("staged".to_string())
}

fn cmd_commit(args: &[String], root: &Path) -> std::io::Result<String> {
    let _lock = Lock::acquire(root)?;
    let msg = args.iter().position(|s| s == "-m").and_then(|i| args.get(i + 1)).cloned().unwrap_or_default();
    let tree = fs::read_to_string(root.join(".rev").join("index")).unwrap_or_default().trim().to_string();
    let mut parents = Vec::new();
    if let Some(p) = read_head_commit(root) { parents.push(p); }
    let commit = Object::Commit { tree, parents, author: "user".to_string(), message: msg };
    let ch = write_object(root, &commit)?;
    let head = fs::read_to_string(root.join(".rev").join("HEAD")).unwrap_or_default();
    let refpath = if let Some(r) = head.strip_prefix("ref: ") {
        root.join(".rev").join(r.trim())
    } else { root.join(".rev").join("HEAD") };
    if let Some(p) = refpath.parent() { fs::create_dir_all(p)?; }
    fs::write(&refpath, format!("{}\n", ch))?;
    Ok(format!("committed {}", &ch[..8]))
}

fn cmd_log(root: &Path) -> std::io::Result<String> {
    let mut cur = read_head_commit(root);
    let mut out = String::new();
    while let Some(h) = cur {
        match read_object(root, &h) {
            Ok(Object::Commit { message, parents, .. }) => {
                out.push_str(&format!("commit {}\n\n    {}\n\n", h, message));
                cur = parents.first().cloned();
            }
            _ => break,
        }
    }
    Ok(out)
}

fn cmd_branch(args: &[String], root: &Path) -> std::io::Result<String> {
    let _lock = Lock::acquire(root)?;
    let args2 = &args[2..];
    let heads_dir = root.join(".rev").join("refs").join("heads");
    let name: String = args2.iter().filter(|a| !a.starts_with('-')).next().cloned().unwrap_or_default();
    if args2.contains(&"-d".to_string()) {
        if name.is_empty() { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "branch name required")); }
        let p = heads_dir.join(&name);
        if p.exists() { fs::remove_file(&p)?; Ok(format!("Deleted branch {}", name)) }
        else { Ok(format!("Branch {} does not exist", name)) }
    } else if args2.contains(&"-c".to_string()) || args2.contains(&"--create".to_string()) {
        if name.is_empty() { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "branch name required")); }
        let commit = read_head_commit(root).unwrap_or_default();
        fs::create_dir_all(&heads_dir)?;
        fs::write(heads_dir.join(&name), format!("{}\n", commit))?;
        Ok(format!("Created branch {}", name))
    } else {
        let mut out = String::new();
        if heads_dir.exists() {
            for e in fs::read_dir(&heads_dir)? {
                let e = e?;
                let fname = e.file_name().to_string_lossy().to_string();
                if !fname.starts_with('-') {
                    out.push_str(&format!("{}\n", fname));
                }
            }
        }
        Ok(out)
    }
}

fn cmd_checkout(args: &[String], root: &Path) -> std::io::Result<String> {
    let _lock = Lock::acquire(root)?;
    let args2 = &args[2..];
    let create = args2.contains(&"-c".to_string()) || args2.contains(&"--create".to_string());
    let name: String = args2.iter().filter(|a| !a.starts_with('-')).next().cloned().unwrap_or_default();
    if name.is_empty() { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "specify branch")); }
    let refpath = root.join(".rev").join("refs").join("heads").join(&name);
    if !refpath.exists() {
        if create {
            let commit = read_head_commit(root).unwrap_or_default();
            fs::create_dir_all(refpath.parent().unwrap())?;
            fs::write(&refpath, format!("{}\n", commit))?;
        } else {
            return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("Branch {} does not exist", name)));
        }
    }
    fs::write(root.join(".rev").join("HEAD"), format!("ref: refs/heads/{}\n", name))?;
    if let Some(h) = read_head_commit(root) {
        if !h.is_empty() {
            if let Ok(Object::Commit { tree, .. }) = read_object(root, &h) {
                let _ = write_tree(root, &tree, root);
            }
        }
    }
    Ok(format!("Switched to branch {}", name))
}

fn cmd_tag(args: &[String], root: &Path) -> std::io::Result<String> {
    let name = args.get(2).cloned().unwrap_or_default();
    if name.is_empty() { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "specify tag")); }
    let commit = read_head_commit(root).unwrap_or_default();
    let dir = root.join(".rev").join("refs").join("tags");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join(&name), format!("{}\n", commit))?;
    Ok(format!("tagged {}", name))
}

fn cmd_diff(root: &Path) -> std::io::Result<String> {
    let head = read_head_commit(root).unwrap_or_default();
    let mut out = String::new();
    if let Ok(Object::Commit { tree, .. }) = read_object(root, &head) {
        let mut entries = Vec::new();
        for e in walkdir(root) {
            if e.to_string_lossy().contains("/.rev/") { continue; }
            let rel = e.strip_prefix(root).unwrap().to_string_lossy().to_string();
            let data = fs::read(&e)?;
            let h = write_object(root, &Object::Blob(data))?;
            entries.push((rel, h));
        }
        if let Ok(Object::Tree(tents)) = read_object(root, &tree) {
            for (mode, name, hash) in &tents {
                if let Some((_, wh)) = entries.iter().find(|(n,_)| n == name) {
                    if wh != hash { out.push_str(&format!("M {}\n", name)); }
                } else { out.push_str(&format!("D {}\n", name)); }
            }
            for (n, h) in &entries {
                if !tents.iter().any(|(_, name, _)| name == n) { out.push_str(&format!("A {}\n", n)); }
            }
        }
    }
    Ok(out)
}

fn tree_files_map(root: &Path, tree_hash: &str) -> std::io::Result<std::collections::HashMap<String, String>> {
    let mut map = std::collections::HashMap::new();
    if let Ok(Object::Tree(entries)) = read_object(root, tree_hash) {
        for (mode, name, hash) in &entries {
            let _ = mode;
            if let Ok(obj) = read_object(root, hash) {
                match obj {
                    Object::Blob(_) => { map.insert(name.clone(), hash.clone()); }
                    Object::Tree(_) => {
                        let sub = tree_files_map(root, hash)?;
                        for (p, h) in &sub {
                            map.insert(format!("{}/{}", name, p), h.clone());
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(map)
}

fn blob_hash(data: &[u8]) -> String {
    let mut v = b"blob ".to_vec();
    v.extend_from_slice(data.len().to_string().as_bytes());
    v.push(0);
    v.extend_from_slice(data);
    crate::core::hash::sha256(&v)
}

fn working_files_map(root: &Path) -> std::io::Result<std::collections::HashMap<String, String>> {
    let mut map = std::collections::HashMap::new();
    collect_working_files(root, root, &mut map)?;
    Ok(map)
}

fn collect_working_files(root: &Path, dir: &Path, out: &mut std::collections::HashMap<String, String>) -> std::io::Result<()> {
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.to_string_lossy().contains("/.rev/") { continue; }
            if p.is_dir() {
                collect_working_files(root, &p, out)?;
            } else {
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().to_string();
                let data = fs::read(&p)?;
                let h = blob_hash(&data);
                out.insert(rel, h);
            }
        }
    }
    Ok(())
}

fn cmd_status(root: &Path) -> std::io::Result<String> {
    let RED = "\x1b[31m";
    let BLUE = "\x1b[34m";
    let ORANGE = "\x1b[38;5;208m";
    let RESET = "\x1b[0m";
    let BOLD = "\x1b[1m";

    let head = read_head_commit(root).unwrap_or_default();
    let branch_name = fs::read_to_string(root.join(".rev").join("HEAD")).ok()
        .and_then(|h| h.trim().strip_prefix("ref: ").map(|s| s.trim().to_string()))
        .and_then(|r| r.strip_prefix("refs/heads/").map(|s| s.to_string()))
        .unwrap_or_else(|| "main".to_string());
    let committed = if !head.is_empty() {
        if let Ok(Object::Commit { tree, .. }) = read_object(root, &head) {
            tree_files_map(root, &tree).unwrap_or_default()
        } else { std::collections::HashMap::new() }
    } else { std::collections::HashMap::new() };

    let index = fs::read_to_string(root.join(".rev").join("index")).unwrap_or_default().trim().to_string();
    let staged = if !index.is_empty() {
        tree_files_map(root, &index).unwrap_or_default()
    } else { committed.clone() };

    let working = working_files_map(root)?;

    let mut out = String::new();
    out.push_str(&format!("{}On branch {}{}\n", BOLD, branch_name, RESET));

    // Staged (blue) - files in index
    let mut staged_list: Vec<_> = staged.iter().collect();
    staged_list.sort_by(|a, b| a.0.cmp(b.0));
    for (path, _) in &staged_list {
        out.push_str(&format!("{}  {}{}\n", BLUE, path, RESET));
    }

    // Modified (red) - in working but hash differs from staged
    let mut work_list: Vec<_> = working.iter().collect();
    work_list.sort_by(|a, b| a.0.cmp(b.0));
    for (path, hash) in &work_list {
        let staged_hash = staged.get(*path);
        if staged_hash != Some(hash) {
            if committed.get(*path).is_some() {
                out.push_str(&format!("{}  {}{}\n", RED, path, RESET));
            } else {
                // Untracked (magenta)
                out.push_str(&format!("{}  {}{}\n", ORANGE, path, RESET));
            }
        }
    }

    // Deleted (red) - in staged but not in working
    for (path, _) in &staged_list {
        if !working.contains_key(*path) {
            out.push_str(&format!("{}  {}{}\n", RED, path, RESET));
        }
    }

    if staged_list.is_empty() && work_list.iter().all(|(p, h)| staged.get(*p) == Some(h)) && staged_list.iter().all(|(p,_)| working.contains_key(*p)) {
        out.push_str("nothing to commit, working tree clean\n");
    }
    Ok(out)
}

fn cmd_remove(args: &[String], root: &Path) -> std::io::Result<String> {
    let targets: Vec<&str> = args[2..].iter().map(|s| s.as_str()).collect();
    if targets.is_empty() { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "usage: vc remove <file>...")); }

    // delete from working tree
    for t in &targets {
        let p = root.join(t);
        if p.exists() { fs::remove_file(&p)?; }
    }

    // rebuild index tree without removed entries
    let index = fs::read_to_string(root.join(".rev").join("index")).unwrap_or_default().trim().to_string();
    if index.is_empty() { return Ok(String::new()); }

    if let Ok(Object::Tree(entries)) = read_object(root, &index) {
        let remove_set: std::collections::HashSet<&str> = targets.iter().copied().collect();
        let new_entries: Vec<(String, String, String)> = entries.into_iter()
            .filter(|(_, name, _)| !remove_set.contains(name.as_str()))
            .collect();
        let new_tree = write_object(root, &Object::Tree(new_entries))?;
        fs::write(root.join(".rev").join("index"), &new_tree)?;
    }
    Ok(String::new())
}

fn cmd_user(args: &[String]) -> std::io::Result<String> {
    let sub = args.get(2).cloned().unwrap_or_default();
    let path = core::auth::auth_path()?;
    let mut store = AuthStore::load(&path)?;
    match sub.as_str() {
        "add" => {
            let username = args.get(3).cloned().unwrap_or_default();
            let password = args.get(4).cloned().unwrap_or_default();
            if username.is_empty() || password.is_empty() {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "usage: vc user add <username> <password>"));
            }
            store.register(&username, &password, UserRole::Member)?;
            store.save(&path)?;
            Ok(format!("user {} created", username))
        }
        "list" => {
            store.save(&path)?;
            let users = store.list_users();
            if users.is_empty() { return Ok("no users".to_string()); }
            let mut out = String::new();
            for u in users {
                out.push_str(&format!("{} ({:?})\n", u.username, u.role));
            }
            Ok(out)
        }
        _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "usage: vc user add|list")),
    }
}

fn cmd_repo(args: &[String]) -> std::io::Result<String> {
    let sub = args.get(2).cloned().unwrap_or_default();
    let path = core::repo_meta::repo_store_path()?;
    let mut store = RepoStore::load(&path)?;
    match sub.as_str() {
        "create" => {
            let name = args.get(3).cloned().unwrap_or_default();
            let owner = args.get(4).cloned().unwrap_or_default();
            if name.is_empty() || owner.is_empty() {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "usage: vc repo create <name> <owner>"));
            }
            let repos_dir = core::repo_meta::server_repos_dir()?;
            let repo_path = repos_dir.join(&name);
            store.create(&name, &owner, &repo_path.to_string_lossy(), "")?;
            store.save(&path)?;
            // initialize the actual repo on disk
            crate::core::repo::init(&repo_path)?;
            Ok(format!("repository {} created by {}", name, owner))
        }
        "list" => {
            store.save(&path)?;
            let repos = store.list();
            if repos.is_empty() { return Ok("no repositories".to_string()); }
            let mut out = String::new();
            for r in repos {
                out.push_str(&format!("{} (owner: {})\n", r.name, r.owner));
            }
            Ok(out)
        }
        _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "usage: vc repo create|list")),
    }
}

fn cmd_pr(args: &[String]) -> std::io::Result<String> {
    let sub = args.get(2).cloned().unwrap_or_default();
    let path = core::pull_request::pr_store_path()?;
    let mut store = PRStore::load(&path)?;
    match sub.as_str() {
        "create" => {
            let source = args.get(3).cloned().unwrap_or_default();
            let target = args.get(4).cloned().unwrap_or_default();
            let title = args.get(5).cloned().unwrap_or_default();
            if source.is_empty() || target.is_empty() || title.is_empty() {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "usage: vc pr create <source> <target> <title>"));
            }
            // Get current HEAD commit as source commit
            let cwd = std::env::current_dir()?;
            let source_commit = crate::core::repo::read_head_commit(&cwd).unwrap_or_default();
            let target_commit = source_commit.clone();
            let id = store.create(&title, "", &source, &target, &source_commit, &target_commit, "user")?;
            store.save(&path)?;
            Ok(format!("pull request #{} created", id))
        }
        "list" => {
            store.save(&path)?;
            let prs = store.list();
            if prs.is_empty() { return Ok("no pull requests".to_string()); }
            let mut out = String::new();
            for pr in prs {
                out.push_str(&format!("#{} {} → {}: {} ({:?})\n", pr.id, pr.source_branch, pr.target_branch, pr.title, pr.status));
            }
            Ok(out)
        }
        "review" => {
            let id: u64 = args.get(3).cloned().unwrap_or_default().parse().map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid PR id")
            })?;
            let approve = args.get(4).cloned().unwrap_or_default() == "approve";
            let comment = args.get(5).cloned().unwrap_or_default();
            store.add_review(id, "user", &comment, approve)?;
            store.save(&path)?;
            Ok(format!("reviewed pull request #{}", id))
        }
        "merge" => {
            let id: u64 = args.get(3).cloned().unwrap_or_default().parse().map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid PR id")
            })?;
            store.merge(id)?;
            store.save(&path)?;
            Ok(format!("pull request #{} merged", id))
        }
        "close" => {
            let id: u64 = args.get(3).cloned().unwrap_or_default().parse().map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid PR id")
            })?;
            store.close(id)?;
            store.save(&path)?;
            Ok(format!("pull request #{} closed", id))
        }
        _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "usage: vc pr create|list|review|merge|close")),
    }
}

fn cmd_show(args: &[String], root: &Path) -> std::io::Result<String> {
    let sub = args.get(2).cloned().unwrap_or_default();
    match sub.as_str() {
        "added" => {
            let index = fs::read_to_string(root.join(".rev").join("index")).unwrap_or_default().trim().to_string();
            if index.is_empty() { return Ok("nothing staged\n".to_string()); }
            let map = tree_files_map(root, &index)?;
            let mut keys: Vec<_> = map.keys().collect();
            keys.sort();
            let mut out = String::new();
            for k in keys { out.push_str(&format!("{}\n", k)); }
            Ok(out)
        }
        "commited" | "committed" => {
            let head = read_head_commit(root).unwrap_or_default();
            if head.is_empty() { return Ok("no commits\n".to_string()); }
            if let Ok(Object::Commit { tree, .. }) = read_object(root, &head) {
                let map = tree_files_map(root, &tree)?;
                let mut keys: Vec<_> = map.keys().collect();
                keys.sort();
                let mut out = String::new();
                for k in keys { out.push_str(&format!("{}\n", k)); }
                Ok(out)
            } else { Ok("no commits\n".to_string()) }
        }
        "pushed" => {
            let p = root.join(".rev").join("pushed");
            let hash = fs::read_to_string(&p).unwrap_or_default().trim().to_string();
            if hash.is_empty() { return Ok("nothing pushed yet\n".to_string()); }
            if let Ok(obj) = read_object(root, &hash) {
                match obj {
                    Object::Commit { tree, .. } => {
                        let map = tree_files_map(root, &tree)?;
                        let mut keys: Vec<_> = map.keys().collect();
                        keys.sort();
                        let mut out = String::new();
                        for k in keys { out.push_str(&format!("{}\n", k)); }
                        Ok(out)
                    }
                    _ => Ok("no pushed ref\n".to_string()),
                }
            } else { Ok("nothing pushed yet\n".to_string()) }
        }
        _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "usage: vc show added|commited|pushed")),
    }
}

fn cmd_merge(args: &[String], root: &Path) -> std::io::Result<String> {
    let _lock = Lock::acquire(root)?;
    let branch = args.get(2).cloned().unwrap_or_default();
    if branch.is_empty() { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "specify branch")); }
    let ours = read_head_commit(root).unwrap_or_default();
    let refpath = root.join(".rev").join("refs").join("heads").join(&branch);
    let theirs = fs::read_to_string(&refpath).ok().map(|s| s.trim().to_string()).unwrap_or_default();
    if ours == theirs { return Ok("Already up to date".to_string()); }
    if theirs.is_empty() { return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("Branch {} does not exist", branch))); }
    let head = fs::read_to_string(root.join(".rev").join("HEAD")).ok().unwrap_or_default();
        if let Some(r) = head.strip_prefix("ref: ") {
            let refpath = root.join(".rev").join(r.trim());
            if let Some(p) = refpath.parent() { fs::create_dir_all(p)?; }
            fs::write(&refpath, format!("{}\n", theirs))?;
            if let Ok(Object::Commit { tree, .. }) = read_object(root, &theirs) {
                let _ = write_tree(root, &tree, root);
            }
            Ok("Fast-forwarded".to_string())
        } else { Err(std::io::Error::new(std::io::ErrorKind::Other, "detached HEAD")) }
}

fn cmd_fsck(root: &Path) -> std::io::Result<String> {
    let mut ok = 0u64;
    let mut bad = 0u64;
    let mut issues: Vec<String> = Vec::new();

    // 1. Verify all objects
    let objdir = root.join(".rev").join("objects");
    if objdir.exists() {
        if let Ok(dirs) = fs::read_dir(&objdir) {
            for d in dirs.flatten() {
                if let Ok(files) = fs::read_dir(d.path()) {
                    for f in files.flatten() {
                        let hash = format!("{}{}", d.file_name().to_string_lossy(), f.file_name().to_string_lossy());
                        match read_object(root, &hash) {
                            Ok(_) => ok += 1,
                            Err(e) => { println!("bad object {}: {}", hash, e); bad += 1; }
                        }
                    }
                }
            }
        }
    }

    // 2. Verify HEAD
    let head_path = root.join(".rev").join("HEAD");
    if head_path.exists() {
        let head = fs::read_to_string(&head_path)?;
        if let Some(r) = head.strip_prefix("ref: ") {
            let ref_path = root.join(".rev").join(r.trim());
            if !ref_path.exists() {
                issues.push(format!("HEAD points to missing ref: {}", r.trim()));
                bad += 1;
            } else {
                let target_hash = fs::read_to_string(&ref_path)?.trim().to_string();
                if !target_hash.is_empty() {
                    match read_object(root, &target_hash) {
                        Ok(_) => ok += 1,
                        Err(e) => { println!("bad ref target {}: {}", target_hash, e); bad += 1; }
                    }
                }
            }
        } else {
            // HEAD is a direct hash
            let target_hash = head.trim();
            if !target_hash.is_empty() {
                match read_object(root, target_hash) {
                    Ok(_) => ok += 1,
                    Err(e) => { println!("bad HEAD target {}: {}", target_hash, e); bad += 1; }
                }
            }
        }
    }

    // 3. Verify branch refs
    let heads_dir = root.join(".rev").join("refs").join("heads");
    if heads_dir.exists() {
        if let Ok(rd) = fs::read_dir(&heads_dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                let hash = fs::read_to_string(e.path())?.trim().to_string();
                if !hash.is_empty() {
                    match read_object(root, &hash) {
                        Ok(_) => ok += 1,
                        Err(e) => { println!("bad branch {} target {}: {}", name, hash, e); bad += 1; }
                    }
                }
            }
        }
    }

    // 4. Verify index
    let index_path = root.join(".rev").join("index");
    if index_path.exists() {
        let index_hash = fs::read_to_string(&index_path)?.trim().to_string();
        if !index_hash.is_empty() {
            match read_object(root, &index_hash) {
                Ok(Object::Tree(_)) => ok += 1,
                Ok(_) => { issues.push(format!("index does not point to a tree object: {}", index_hash)); bad += 1; }
                Err(e) => { println!("bad index target {}: {}", index_hash, e); bad += 1; }
            }
        }
    }

    if !issues.is_empty() {
        for issue in &issues { println!("issue: {}", issue); }
    }
    Ok(format!("{} objects ok, {} bad", ok, bad))
}

fn cmd_remote(args: &[String], root: &Path) -> std::io::Result<String> {
    let args2 = &args[2..];
    if args2.is_empty() || args2 == &["list"] {
        let mut out = String::new();
        for r in list_remotes(root)? { out.push_str(&format!("{}\t{}\n", r.name, r.url)); }
        return Ok(out);
    }
    match args2[0].as_str() {
        "add" => {
            if args2.len() < 3 { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "usage: remote add <name> <url>")); }
            add_remote(root, &args2[1], &args2[2])?;
            Ok("remote added".to_string())
        }
        "remove" | "rm" => {
            if args2.len() < 2 { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "usage: remote remove <name>")); }
            remove_remote(root, &args2[1])?;
            Ok("remote removed".to_string())
        }
        _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "unknown remote subcommand")),
    }
}

async fn cmd_fetch(root: &Path, remote_name: &str) -> std::io::Result<String> {
    let remote = get_remote(root, remote_name)?.ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, format!("remote {}", remote_name)))?;
    let url = remote.url.trim_end_matches('/');
    let mut req = reqwest::Client::new().get(&format!("{}/refs", url));
    if let Some(t) = bearer_token() {
        req = req.header("Authorization", format!("Bearer {}", t));
    }
    let resp = req.send().await.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    if resp.status() == 401 {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "authentication required: set VC_TOKEN"));
    }
    if !resp.status().is_success() {
        return Err(std::io::Error::new(std::io::ErrorKind::Other, format!("server returned {}", resp.status())));
    }
    let refs_json: Vec<RefInfo> = resp.json().await.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    let mut queue: Vec<String> = refs_json.iter().map(|i| i.hash.clone()).collect();
    let mut visited: HashSet<String> = HashSet::new();
    let mut fetched = 0u64;
    while let Some(hash) = queue.pop() {
        if !visited.insert(hash.clone()) { continue; }
        fetch_object(root, &hash, &url).await?;
        fetched += 1;
        if let Ok(obj) = read_object(root, &hash) {
            match obj {
                Object::Commit { tree, parents, .. } => {
                    queue.push(tree);
                    queue.extend(parents.into_iter());
                }
                Object::Tree(entries) => {
                    for (_, _, h) in &entries { queue.push(h.clone()); }
                }
                Object::Blob(_) => {}
            }
        }
    }
    // write remote-tracking refs
    let rtdir = root.join(".rev").join("refs").join("remotes").join(&remote.name);
    fs::create_dir_all(&rtdir)?;
    for info in &refs_json {
        let short = info.ref_name.strip_prefix("refs/heads/").unwrap_or(&info.ref_name);
        fs::write(rtdir.join(&short), format!("{}\n", info.hash))?;
    }
    Ok(format!("fetched {} objects from {}", fetched, remote_name))
}

fn bearer_token() -> Option<String> {
    std::env::var("VC_TOKEN").ok()
}

async fn fetch_object(root: &Path, hash: &str, url: &str) -> std::io::Result<()> {
    let p = object_path(root, hash);
    if p.exists() { return Ok(()); }
    let client = reqwest::Client::new();
    let mut req = client.get(&format!("{}/objects/{}", url, hash));
    if let Some(t) = bearer_token() {
        req = req.header("Authorization", format!("Bearer {}", t));
    }
    let body = {
        let resp = req.send().await.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
        if resp.status() == 401 {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "authentication required: set VC_TOKEN"));
        }
        if !resp.status().is_success() {
            return Err(std::io::Error::new(std::io::ErrorKind::Other, format!("server returned {}", resp.status())));
        }
        resp.bytes().await.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?
    };
    if let Some(parent) = p.parent() { fs::create_dir_all(parent)?; }
    fs::write(&p, &body)?;
    Ok(())
}

async fn cmd_push(root: &Path, remote_name: &str, branch: &str) -> std::io::Result<String> {
    if branch.is_empty() { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "usage: push <remote> <branch>")); }
    let remote = get_remote(root, remote_name)?.ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, format!("remote {}", remote_name)))?;
    let url = remote.url.trim_end_matches('/');
    let hash = read_head_commit(root).unwrap_or_default();
    if hash.is_empty() { return Err(std::io::Error::new(std::io::ErrorKind::Other, "nothing to push")); }
    // collect all objects reachable from head commit and push them
    let mut to_push = Vec::new();
    collect_objects(root, &hash, &mut to_push);
    let client = reqwest::Client::new();
    for h in &to_push {
        let p = object_path(root, h);
        let data = fs::read(&p)?;
        let mut req = client.put(&format!("{}/objects/{}", url, h)).body(data);
        if let Some(t) = bearer_token() {
            req = req.header("Authorization", format!("Bearer {}", t));
        }
        let resp = req.send().await.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
        if resp.status() == 401 {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "authentication required: set VC_TOKEN"));
        }
        if !resp.status().is_success() {
            return Err(std::io::Error::new(std::io::ErrorKind::Other, format!("server returned {}", resp.status())));
        }
    }
    // atomic ref update
    let update = RefUpdate { ref_name: format!("refs/heads/{}", branch), old_hash: None, new_hash: hash.clone() };
    let mut req = client.put(&format!("{}/refs/refs/heads/{}", url, branch)).json(&update);
    if let Some(t) = bearer_token() {
        req = req.header("Authorization", format!("Bearer {}", t));
    }
    let resp = req.send().await.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    if resp.status() == 401 {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "authentication required: set VC_TOKEN"));
    }
    if resp.status() == 409 {
        return Err(std::io::Error::new(std::io::ErrorKind::Other, "push rejected: remote ref has changed (non-fast-forward)"));
    }
    if !resp.status().is_success() {
        return Err(std::io::Error::new(std::io::ErrorKind::Other, format!("push rejected: {}", resp.status())));
    }
    if resp.status().is_success() {
        let _ = fs::write(root.join(".rev").join("pushed"), format!("{}\n", hash));
        Ok(format!("pushed {} to {}/{}", &hash[..8], remote_name, branch))
    } else { Err(std::io::Error::new(std::io::ErrorKind::Other, format!("push rejected: {}", resp.status()))) }
}

fn collect_objects(root: &Path, hash: &str, out: &mut Vec<String>) {
    if out.contains(&hash.to_string()) { return; }
    out.push(hash.to_string());
    if let Ok(obj) = read_object(root, hash) {
        match obj {
            Object::Commit { tree, parents, .. } => {
                collect_tree(root, &tree, out);
                for p in &parents { collect_objects(root, p, out); }
            }
            Object::Tree(entries) => {
                for (_, _, h) in &entries { collect_objects(root, h, out); }
            }
            Object::Blob(_) => {}
        }
    }
}

fn collect_tree(root: &Path, hash: &str, out: &mut Vec<String>) {
    if out.contains(&hash.to_string()) { return; }
    out.push(hash.to_string());
    if let Ok(Object::Tree(entries)) = read_object(root, hash) {
        for (mode, name, h) in &entries {
            let _ = mode; let _ = name;
            collect_objects(root, h, out);
        }
    }
}

fn write_tree(root: &Path, tree_hash: &str, dir: &Path) -> std::io::Result<()> {
    if let Ok(Object::Tree(entries)) = read_object(root, tree_hash) {
        for (mode, name, hash) in &entries {
            let p = dir.join(name);
            let _ = mode;
            if let Ok(obj) = read_object(root, hash) {
                match obj {
                    Object::Blob(data) => { fs::write(&p, data)?; }
                    Object::Tree(_) => { fs::create_dir_all(&p)?; write_tree(root, hash, &p)?; }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

async fn cmd_pull(root: &Path, remote_name: &str, branch: &str) -> std::io::Result<String> {
    cmd_fetch(root, remote_name).await?;
    // merge remote-tracking ref
    let rt = root.join(".rev").join("refs").join("remotes").join(remote_name).join(branch);
    let theirs = fs::read_to_string(&rt).ok().map(|s| s.trim().to_string()).unwrap_or_default();
    if theirs.is_empty() { return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no remote branch")); }
    // temporarily set HEAD? We merge into current branch via fast-forward if possible
    let ours = read_head_commit(root).unwrap_or_default();
    if ours == theirs { return Ok("Already up to date".to_string()); }
    let head = fs::read_to_string(root.join(".rev").join("HEAD")).ok().unwrap_or_default();
        if let Some(r) = head.strip_prefix("ref: ") {
            let refpath = root.join(".rev").join(r.trim());
            if let Some(p) = refpath.parent() { fs::create_dir_all(p)?; }
            fs::write(&refpath, format!("{}\n", theirs))?;
            if let Ok(Object::Commit { tree, .. }) = read_object(root, &theirs) {
                let _ = write_tree(root, &tree, root);
            }
            Ok(format!("pulled and fast-forwarded to {}", theirs))
        } else { Err(std::io::Error::new(std::io::ErrorKind::Other, "detached HEAD")) }
}

async fn cmd_clone(url: &str, dir: Option<&str>) -> std::io::Result<String> {
    let dir = dir.unwrap_or("repo");
    let target = std::env::current_dir()?.join(dir);
    fs::create_dir_all(&target)?;
    repo::init(&target)?;
    let url = url.trim_end_matches('/');
    let mut req = reqwest::Client::new().get(&format!("{}/refs", url));
    if let Some(t) = bearer_token() {
        req = req.header("Authorization", format!("Bearer {}", t));
    }
    let resp = req.send().await.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    if resp.status() == 401 {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "authentication required: set VC_TOKEN"));
    }
    if !resp.status().is_success() {
        return Err(std::io::Error::new(std::io::ErrorKind::Other, format!("server returned {}", resp.status())));
    }
    let refs_json: Vec<RefInfo> = resp.json().await.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    let mut queue: Vec<String> = refs_json.iter().map(|i| i.hash.clone()).collect();
    let mut visited: HashSet<String> = HashSet::new();
    let mut fetched = 0u64;
    while let Some(hash) = queue.pop() {
        if !visited.insert(hash.clone()) { continue; }
        fetch_object(&target, &hash, url).await?;
        fetched += 1;
        if let Ok(obj) = read_object(&target, &hash) {
            match obj {
                Object::Commit { tree, parents, .. } => {
                    queue.push(tree);
                    queue.extend(parents.into_iter());
                }
                Object::Tree(entries) => {
                    for (_, _, h) in &entries { queue.push(h.clone()); }
                }
                Object::Blob(_) => {}
            }
        }
    }
    if let Some(info) = refs_json.first() {
        let short = info.ref_name.strip_prefix("refs/heads/").unwrap_or(&info.ref_name);
        fs::write(target.join(".rev").join("HEAD"), format!("ref: refs/heads/{}\n", short))?;
        fs::write(target.join(".rev").join("refs").join("heads").join(short), format!("{}\n", info.hash))?;
        if let Ok(Object::Commit { tree, .. }) = read_object(&target, &info.hash) {
            let _ = write_tree(&target, &tree, &target);
        }
    }
    let _ = add_remote(&target, "origin", url);
    Ok(format!("cloned {} objects into {}", fetched, dir))
}

async fn cmd_serve(port: String) {
    println!("serving on port {}", port);
    // minimal HTTP server using tokio
    use tokio::net::TcpListener;
    let addr = format!("0.0.0.0:{}", port);
    let listener = TcpListener::bind(&addr).await.expect("bind");
    loop {
        let (stream, _) = listener.accept().await.expect("accept");
        tokio::spawn(async move { handle_conn(stream).await; });
    }
}

async fn handle_conn(mut stream: tokio::net::TcpStream) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut buf = [0u8; 8192];
    let n = match stream.read(&mut buf).await {
        Ok(n) => n,
        Err(_) => return,
    };
    let req = String::from_utf8_lossy(&buf[..n]);
    let mut lines = req.lines();
    let request_line = lines.next().unwrap_or("");
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 { return; }
    let method = parts[0];
    let path = parts[1];

    // read body if content-length
    let mut body = Vec::new();
    if let Some(cl) = req.lines().find(|l| l.to_lowercase().starts_with("content-length:")).and_then(|l| l.split(':').nth(1)).and_then(|s| s.trim().parse::<usize>().ok()) {
        // already read some; need more
        let mut remaining = cl;
        // buf may contain body already
        let header_end = req.find("\r\n\r\n").map(|i| i + 4).unwrap_or(0);
        let already = n.saturating_sub(header_end);
        body.extend_from_slice(&buf[header_end..header_end + already.min(cl)]);
        remaining = cl.saturating_sub(already);
        while remaining > 0 {
            let mut tmp = [0u8; 4096];
            let r = stream.read(&mut tmp).await.unwrap_or(0);
            if r == 0 { break; }
            body.extend_from_slice(&tmp[..r]);
            remaining = remaining.saturating_sub(r);
        }
    }

    // find repo root: current dir's .rev (server serves its cwd repo)
    let root = std::env::current_dir().unwrap();
    let server_token = std::env::var("VC_SERVER_TOKEN").ok();
    // extract bearer token from Authorization header
    let client_token = req.lines().find(|l| l.to_lowercase().starts_with("authorization:")).and_then(|l| l.splitn(2, ':').nth(1)).map(|s| s.trim().to_string()).and_then(|s| s.strip_prefix("Bearer ").map(|s| s.to_string()));
    let resp = handle_http(method, path, &body, &root, &server_token, &client_token);
    let _ = stream.write_all(resp.as_bytes()).await;
}

fn handle_http(method: &str, path: &str, body: &[u8], root: &Path, server_token: &Option<String>, client_token: &Option<String>) -> String {
    // Authentication: if server requires a token, client must send it on all requests
    let auth_required = server_token.is_some();
    let auth_ok = server_token.as_ref().map_or(true, |t| client_token.as_ref() == Some(t));

    if auth_required && !auth_ok {
        return "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n".to_string();
    }

    let obj_prefix = "/objects/";
    let ref_prefix = "/refs/";
    if path == "/refs" && method == "GET" {
        // list refs
        let mut infos = Vec::new();
        let heads = root.join(".rev").join("refs").join("heads");
        if heads.exists() {
            if let Ok(rd) = fs::read_dir(&heads) {
                for e in rd.flatten() {
                    if let Ok(h) = fs::read_to_string(e.path()) {
                        infos.push(RefInfo { ref_name: format!("refs/heads/{}", e.file_name().to_string_lossy()), hash: h.trim().to_string() });
                    }
                }
            }
        }
        let json = serde_json::to_string(&infos).unwrap_or_default();
        return format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", json.len(), json);
    }
    if path.starts_with(obj_prefix) && method == "GET" {
        let hash = &path[obj_prefix.len()..];
        let p = object_path(root, hash);
        if let Ok(data) = fs::read(&p) {
            return format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", data.len()) + &String::from_utf8_lossy(&data);
        } else {
            return "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string();
        }
    }
    if path.starts_with(obj_prefix) && method == "PUT" {
        let hash = &path[obj_prefix.len()..];
        let p = object_path(root, hash);
        if let Some(parent) = p.parent() { let _ = fs::create_dir_all(parent); }
        if fs::write(&p, body).is_ok() {
            return "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_string();
        }
        return "HTTP/1.1 500\r\nContent-Length: 0\r\n\r\n".to_string();
    }
    if path.starts_with(ref_prefix) && method == "PUT" {
        // Acquire exclusive lock for atomic ref update
        let _lock = match Lock::acquire(root) {
            Ok(l) => l,
            Err(_) => return "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n".to_string(),
        };
        let ref_name = &path[ref_prefix.len()..];
        let update: RefUpdate = serde_json::from_slice(body).unwrap_or(RefUpdate { ref_name: ref_name.to_string(), old_hash: None, new_hash: String::new() });
        let refpath = root.join(".rev").join(&update.ref_name);
        // atomic CAS
        let old = fs::read_to_string(&refpath).ok().map(|s| s.trim().to_string());
        if update.old_hash.is_none() || old.as_ref() == update.old_hash.as_ref() {
            if let Some(p) = refpath.parent() { let _ = fs::create_dir_all(p); }
            let _ = fs::write(&refpath, format!("{}\n", update.new_hash));
            return "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_string();
        } else {
            return "HTTP/1.1 409 Conflict\r\nContent-Length: 0\r\n\r\n".to_string();
        }
    }
    if path == "/refs" && method == "PUT" {
        // Acquire exclusive lock for atomic bulk ref update
        let _lock = match Lock::acquire(root) {
            Ok(l) => l,
            Err(_) => return "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n".to_string(),
        };
        // bulk ref update
        let updates: Vec<RefUpdate> = serde_json::from_slice(body).unwrap_or_default();
        for u in &updates {
            let refpath = root.join(".rev").join(&u.ref_name);
            let old = fs::read_to_string(&refpath).ok().map(|s| s.trim().to_string());
            if u.old_hash.is_none() || old.as_ref() == u.old_hash.as_ref() {
                if let Some(p) = refpath.parent() { let _ = fs::create_dir_all(p); }
                let _ = fs::write(&refpath, format!("{}\n", u.new_hash));
            } else {
                return "HTTP/1.1 409 Conflict\r\nContent-Length: 0\r\n\r\n".to_string();
            }
        }
        return "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_string();
    }

    // Web interface routes
    let data_dir = std::env::current_dir().unwrap().join("data");
    if path == "/" && method == "GET" {
        let store = RepoStore::load(&data_dir.join("repos.json")).unwrap_or(RepoStore { repos: std::collections::HashMap::new() });
        let repos = store.list();
        let html = html_page("VC", &format!(
            "<h1>VC Repositories</h1>
            <p>Welcome to VC — a distributed version control system.</p>
            <table class=\"data-table\">
                <thead><tr><th>Name</th><th>Owner</th><th>Description</th></tr></thead>
                <tbody>
                    {}
                </tbody>
            </table>
            <p><a href=\"/users\">Users</a> &bull; <a href=\"/prs\">Pull Requests</a></p>",
            render_repo_rows(&repos)
        ));
        return http_html(&html);
    }
    if path.starts_with("/repos/") && method == "GET" {
        let name = &path["/repos/".len()..];
        let store = RepoStore::load(&data_dir.join("repos.json")).unwrap_or(RepoStore { repos: std::collections::HashMap::new() });
        if let Some(repo) = store.get(name) {
            let html = html_page(&format!("Repo: {}", repo.name), &format!(
                "<h1>Repository: {}</h1>
                <table class=\"info-table\">
                    <tr><th>Name</th><td>{}</td></tr>
                    <tr><th>Owner</th><td>{}</td></tr>
                    <tr><th>Description</th><td>{}</td></tr>
                    <tr><th>Created</th><td>{}</td></tr>
                </table>
                <p><a href=\"/\">&larr; Back to repositories</a></p>",
                repo.name, repo.name, repo.owner, repo.description, format_time(repo.created_at)
            ));
            return http_html(&html);
        } else {
            return http_404();
        }
    }
    if path == "/prs" && method == "GET" {
        let store = PRStore::load(&data_dir.join("pull_requests.json")).unwrap_or(PRStore { prs: std::collections::HashMap::new(), next_id: 1 });
        let prs = store.list();
        let html = html_page("Pull Requests", &format!(
            "<h1>Pull Requests</h1>
            <table class=\"data-table\">
                <thead><tr><th>ID</th><th>Title</th><th>Source</th><th>Target</th><th>Author</th><th>Status</th></tr></thead>
                <tbody>
                    {}
                </tbody>
            </table>
            <p><a href=\"/\">&larr; Back to home</a></p>",
            render_pr_rows(&prs)
        ));
        return http_html(&html);
    }
    if path == "/users" && method == "GET" {
        let store = AuthStore::load(&data_dir.join("users.json")).unwrap_or(AuthStore { users: std::collections::HashMap::new(), sessions: std::collections::HashMap::new() });
        let users = store.list_users();
        let html = html_page("Users", &format!(
            "<h1>Users</h1>
            <table class=\"data-table\">
                <thead><tr><th>Username</th><th>Role</th></tr></thead>
                <tbody>
                    {}
                </tbody>
            </table>
            <p><a href=\"/\">&larr; Back to home</a></p>",
            render_user_rows(&users)
        ));
        return http_html(&html);
    }

    http_404()
}

fn http_html(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{}", body.len(), body)
}

fn http_404() -> String {
    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string()
}

fn html_page(title: &str, content: &str) -> String {
    format!(
        "<!DOCTYPE html>
<html lang=\"en\">
<head>
    <meta charset=\"UTF-8\">
    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">
    <title>{title} — VC</title>
    <style>
        * {{ margin: 0; padding: 0; box-sizing: border-box; }}
        body {{
            font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, Oxygen, Ubuntu, Cantarell, sans-serif;
            background: #f5f5f7;
            color: #333;
            line-height: 1.6;
        }}
        header {{
            background: #1a1a1a;
            color: #fff;
            padding: 1rem 2rem;
            position: sticky;
            top: 0;
            z-index: 100;
        }}
        header h1 {{
            font-size: 1.25rem;
            font-weight: 600;
            letter-spacing: -0.5px;
        }}
        header a {{
            color: #4da6ff;
            text-decoration: none;
            margin-left: 1.5rem;
            font-size: 0.9rem;
        }}
        header a:hover {{ text-decoration: underline; }}
        main {{ max-width: 1000px; margin: 2rem auto; padding: 0 1rem; }}
        h1 {{
            font-size: 2rem;
            margin-bottom: 1rem;
            color: #1a1a1a;
        }}
        p {{ margin-bottom: 1rem; color: #666; }}
        .data-table, .info-table {{
            width: 100%;
            border-collapse: collapse;
            background: #fff;
            border-radius: 8px;
            overflow: hidden;
            box-shadow: 0 1px 3px rgba(0,0,0,0.1);
            margin-bottom: 1.5rem;
        }}
        .data-table th, .data-table td,
        .info-table th, .info-table td {{
            padding: 1rem;
            text-align: left;
            border-bottom: 1px solid #e5e5e5;
        }}
        .data-table th, .info-table th {{
            background: #f9f9f9;
            font-weight: 600;
            font-size: 0.85rem;
            text-transform: uppercase;
            letter-spacing: 0.5px;
            color: #666;
        }}
        .data-table tr:last-child td {{ border-bottom: none; }}
        .data-table tr:hover {{ background: #fafafa; }}
        .status-badge {{
            display: inline-block;
            padding: 0.2rem 0.6rem;
            border-radius: 12px;
            font-size: 0.75rem;
            font-weight: 600;
            text-transform: uppercase;
        }}
        .status-open {{ background: #e7f5ff; color: #0066cc; }}
        .status-merged {{ background: #e6f4ea; color: #2e7d32; }}
        .status-closed {{ background: #fdecea; color: #c62828; }}
        .role-badge {{
            display: inline-block;
            padding: 0.15rem 0.5rem;
            border-radius: 10px;
            font-size: 0.7rem;
            font-weight: 600;
            background: #e5e5e5;
            color: #333;
        }}
        .nav-links {{
            margin-top: 1rem;
        }}
        .nav-links a {{
            color: #0066cc;
            text-decoration: none;
        }}
        .nav-links a:hover {{ text-decoration: underline; }}
    </style>
</head>
<body>
    <header>
        <h1>VC</h1>
        <a href=\"/\">Repositories</a>
        <a href=\"/users\">Users</a>
        <a href=\"/prs\">Pull Requests</a>
    </header>
    <main>
        {content}
    </main>
</body>
</html>"
    )
}

fn render_repo_rows(repos: &[&core::repo_meta::RepoMeta]) -> String {
    if repos.is_empty() {
        return "<tr><td colspan=\"3\" style=\"text-align:center; padding: 2rem; color: #666;\">No repositories found.</td></tr>".to_string();
    }
    repos.iter().map(|r| format!(
        "<tr><td><a href=\"/repos/{}\"><strong>{}</strong></a></td><td>{}</td><td>{}</td></tr>",
        r.name, r.name, r.owner, if r.description.is_empty() { "—" } else { &r.description }
    )).collect::<Vec<_>>().join("")
}

fn render_pr_rows(prs: &[&core::pull_request::PullRequest]) -> String {
    if prs.is_empty() {
        return "<tr><td colspan=\"6\" style=\"text-align:center; padding: 2rem; color: #666;\">No pull requests found.</td></tr>".to_string();
    }
    prs.iter().map(|pr| {
        let status_class = match pr.status {
            core::pull_request::PRStatus::Open => "status-open",
            core::pull_request::PRStatus::Merged => "status-merged",
            core::pull_request::PRStatus::Closed => "status-closed",
        };
        let status_text = match pr.status {
            core::pull_request::PRStatus::Open => "Open",
            core::pull_request::PRStatus::Merged => "Merged",
            core::pull_request::PRStatus::Closed => "Closed",
        };
        format!(
            "<tr><td><strong>#{}</strong></td><td>{}</td><td><code>{}</code></td><td><code>{}</code></td><td>{}</td><td><span class=\"status-badge {}\">{}</span></td></tr>",
            pr.id, pr.title, pr.source_branch, pr.target_branch, pr.author, status_class, status_text
        )
    }).collect::<Vec<_>>().join("")
}

fn render_user_rows(users: &[&core::auth::User]) -> String {
    if users.is_empty() {
        return "<tr><td colspan=\"2\" style=\"text-align:center; padding: 2rem; color: #666;\">No users found.</td></tr>".to_string();
    }
    users.iter().map(|u| {
        let role_text = match u.role {
            core::auth::UserRole::Admin => "Admin",
            core::auth::UserRole::Member => "Member",
            core::auth::UserRole::Guest => "Guest",
        };
        format!("<tr><td>{}</td><td><span class=\"role-badge\">{}</span></td></tr>", u.username, role_text)
    }).collect::<Vec<_>>().join("")
}

fn format_time(ts: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let diff = now.saturating_sub(ts);
    let days = diff / 86400;
    if days == 0 { "Just now".to_string() }
    else if days == 1 { "1 day ago".to_string() }
    else if days < 30 { format!("{} days ago", days) }
    else { format!("{} days ago", days) }
}

fn walkdir(root: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walkdir(&p));
            } else { out.push(p); }
        }
    }
    out
}

fn print_help() {
    println!("vc - VC distributed version control");
    println!("");
    println!("Usage: vc <command> [args]");
    println!("");
    println!("Core:");
    println!("  init                      Initialize a new VC repository");
    println!("  add <path>                Stage file(s) for commit");
    println!("  commit -m <msg>           Create a commit from staged changes");
    println!("  log                       Show commit history");
    println!("  status                    Show working tree status (color-coded)");
    println!("  diff                      Show unstaged changes vs HEAD");
    println!("  remove|rm <file>...        Remove file(s) from working tree and index");
    println!("  show added                List staged files");
    println!("  show commited             List files in HEAD commit");
    println!("  show pushed               List files last pushed");
    println!("  checkout <branch>         Switch/create a branch and checkout files");
    println!("  branch [-c|-d] <name>     List, create (-c), or delete (-d) a branch");
    println!("  tag <name>                Tag current commit");
    println!("  merge <branch>            Fast-forward merge a branch into HEAD");
    println!("  fsck                      Verify object integrity");
    println!("");
    println!("Remote:");
    println!("  remote add <name> <url>   Add a remote repository");
    println!("  remote list               List configured remotes");
    println!("  remote remove <name>      Remove a remote");
    println!("  fetch <remote>            Fetch objects and refs from a remote");
    println!("  push <remote> <branch>    Push a branch to a remote (atomic)");
    println!("  pull <remote> <branch>    Fetch and fast-forward merge");
    println!("  clone <url> [dir]         Clone a remote repository");
    println!("  serve [port]              Start the VC HTTP remote server");
    println!("");
    println!("Users:");
    println!("  user add <user> <pass>    Register a user account");
    println!("  user list                 List registered users");
    println!("");
    println!("Repositories:");
    println!("  repo create <name> <owner> Create a repository");
    println!("  repo list                 List repositories");
    println!("");
    println!("Pull Requests:");
    println!("  pr create <src> <dst> <title>  Create a pull request");
    println!("  pr list                     List pull requests");
    println!("  pr review <id> <approve|reject> <comment>  Review a PR");
    println!("  pr merge <id>               Merge a pull request");
    println!("  pr close <id>               Close a pull request");
    println!("");
    println!("Options:");
    println!("  -h, --help                Show this help message");
}

fn read_head_commit(root: &Path) -> Option<String> {
    let head = fs::read_to_string(root.join(".rev").join("HEAD")).ok()?;
    let head = head.trim();
    if let Some(r) = head.strip_prefix("ref: ") {
        fs::read_to_string(root.join(".rev").join(r)).ok().map(|s| s.trim().to_string())
    } else { Some(head.to_string()) }
}

fn object_path(root: &Path, hash: &str) -> std::path::PathBuf {
    let (dir, file) = hash.split_at(2);
    root.join(".rev").join("objects").join(dir).join(file)
}
