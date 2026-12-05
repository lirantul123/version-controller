mod core;
use core::object::{Object, write_object, read_object};
use core::repo;
use std::env;
use std::fs;
use std::path::Path;

fn main() {
    let args: Vec<String> = env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("help");
    let cwd = env::current_dir().unwrap();
    match cmd {
        "init" => {
            repo::init(&cwd).unwrap();
            println!("Initialized empty REV repository");
        }
        "add" => {
            // stage all files in cwd (naive)
            let mut entries = Vec::new();
            for e in walkdir(&cwd) {
                if e.to_string_lossy().contains("/.rev/") { continue; }
                let rel = e.strip_prefix(&cwd).unwrap().to_string_lossy().to_string();
                let data = fs::read(&e).unwrap();
                let h = write_object(&cwd, &Object::Blob(data)).unwrap();
                entries.push(("100644".to_string(), rel, h));
            }
            // write index tree hash to .rev/index
            let th = write_object(&cwd, &Object::Tree(entries)).unwrap();
            fs::write(cwd.join(".rev").join("index"), th).unwrap();
            println!("staged");
        }
        "commit" => {
            let msg = args.iter().position(|s| s=="-m").and_then(|i| args.get(i+1)).cloned().unwrap_or_default();
            let tree = fs::read_to_string(cwd.join(".rev").join("index")).unwrap_or_default();
            let tree = tree.trim().to_string();
            let parent = read_head_commit(&cwd);
            let mut parents = Vec::new();
            if let Some(p) = parent { parents.push(p); }
            let commit = Object::Commit { tree, parents, author: "user".to_string(), message: msg };
            let ch = write_object(&cwd, &commit).unwrap();
            // update branch ref
            let head = fs::read_to_string(cwd.join(".rev").join("HEAD")).unwrap();
            let refpath = if let Some(r) = head.strip_prefix("ref: ") {
                cwd.join(".rev").join(r.trim())
            } else { cwd.join(".rev").join("HEAD") };
            if let Some(parent) = refpath.parent() { fs::create_dir_all(parent).ok(); }
            fs::write(&refpath, format!("{}\n", ch)).unwrap();
            println!("committed {}", &ch[..8]);
        }
        "status" => {
            println!("On branch main");
            println!("nothing to commit, working tree clean (approx)");
        }
        "branch" => {
            let refs = std::fs::read_dir(cwd.join(".rev").join("refs").join("heads")).unwrap();
            for r in refs.flatten() {
                println!("{}", r.file_name().to_string_lossy());
            }
        }
        "checkout" => {
            let name = args.get(2).cloned().unwrap_or_default();
            if name.is_empty() { println!("specify branch"); } else {
                let refpath = cwd.join(".rev").join("refs").join("heads").join(&name);
                if !refpath.exists() { fs::write(&refpath, "").ok(); }
                fs::write(cwd.join(".rev").join("HEAD"), format!("ref: refs/heads/{}\n", name)).ok();
                println!("Switched to branch {}", name);
            }
        }
        "tag" => {
            let name = args.get(2).cloned().unwrap_or_default();
            if name.is_empty() { println!("specify tag"); } else {
                let commit = read_head_commit(&cwd).unwrap_or_default();
                let dir = cwd.join(".rev").join("refs").join("tags");
                fs::create_dir_all(&dir).ok();
                fs::write(dir.join(&name), format!("{}\n", commit)).ok();
                println!("tagged {}", name);
            }
        }
        "log" => {
            let mut cur = read_head_commit(&cwd);
            while let Some(h) = cur {
                match read_object(&cwd, &h) {
                    Ok(Object::Commit { message, parents, .. }) => {
                        println!("commit {}", h);
                        println!("\n    {}\n", message);
                        cur = parents.first().cloned();
                    }
                    _ => break,
                }
            }
        }
        _ => println!("unknown command"),
    }
}

fn walkdir(root: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walkdir(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

fn read_head_commit(root: &Path) -> Option<String> {
    let head = fs::read_to_string(root.join(".rev").join("HEAD")).ok()?;
    let head = head.trim();
    if let Some(r) = head.strip_prefix("ref: ") {
        fs::read_to_string(root.join(".rev").join(r)).ok().map(|s| s.trim().to_string())
    } else {
        Some(head.to_string())
    }
}
