use nexus_database::Database;
use nexus_security::paths::PathRoots;
use nexus_security::{
    contains_shell_metachars, normalize_app_key, sanitize_url, validate_process_launch, Gate, Permission,
    PermissionMode, Risk, SecurityManager,
};
use std::path::PathBuf;
use std::sync::Arc;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nexus-sec-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn test_roots(base: &PathBuf) -> PathRoots {
    PathRoots {
        home: base.clone(),
        desktop: base.join("Desktop"),
        documents: base.join("Documents"),
        downloads: base.join("Downloads"),
        app_data: base.join("AppData").join("NEXUS AI"),
        workspace: base.join("AppData").join("NEXUS AI").join("workspace"),
    }
}

fn setup(tag: &str) -> (SecurityManager, PathBuf, PathRoots) {
    let base = temp_dir(tag);
    let roots = test_roots(&base);
    for d in [&roots.desktop, &roots.documents, &roots.downloads, &roots.workspace] {
        std::fs::create_dir_all(d).unwrap();
    }
    let db = Arc::new(Database::open_in_memory().unwrap());
    let mgr = SecurityManager::new(db, roots.clone());
    (mgr, base, roots)
}

#[test]
fn permission_keys_are_unique_and_roundtrip() {
    let mut keys: Vec<&str> = Permission::ALL.iter().map(|p| p.key()).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), Permission::ALL.len());
    for p in Permission::ALL {
        assert_eq!(Permission::from_key(p.key()), Some(p));
        assert!(!p.title().is_empty());
        assert!(!p.description().is_empty());
    }
    assert_eq!(Permission::from_key("nope"), None);
    assert_eq!(Permission::FileDelete.risk(), Risk::High);
    assert_eq!(Permission::SystemInfo.risk(), Risk::Low);
}

#[test]
fn default_mode_asks_then_set_mode_changes_gate() {
    let (mgr, _base, _roots) = setup("modes");
    assert_eq!(mgr.permission_mode(Permission::ScreenCapture), PermissionMode::Ask);
    assert_eq!(mgr.check(Permission::ScreenCapture), Gate::NeedsApproval);

    mgr.set_mode(Permission::ScreenCapture, PermissionMode::Always).unwrap();
    assert_eq!(mgr.check(Permission::ScreenCapture), Gate::Allowed);

    mgr.set_mode(Permission::ScreenCapture, PermissionMode::Denied).unwrap();
    match mgr.check(Permission::ScreenCapture) {
        Gate::Blocked(msg) => assert!(msg.contains("denied"), "{msg}"),
        other => panic!("expected blocked, got {other:?}"),
    }
}

#[test]
fn emergency_stop_blocks_everything_until_cleared() {
    let (mgr, _base, _roots) = setup("estop");
    mgr.grant_always(Permission::SystemInfo);
    assert_eq!(mgr.check(Permission::SystemInfo), Gate::Allowed);

    mgr.emergency_stop("test stop");
    assert!(mgr.is_emergency_stopped());
    assert_eq!(mgr.emergency_reason().as_deref(), Some("test stop"));
    for p in Permission::ALL {
        assert!(matches!(mgr.check(p), Gate::Blocked(_)), "{p:?} must be blocked");
    }

    mgr.clear_emergency_stop();
    assert!(!mgr.is_emergency_stopped());
    assert_eq!(mgr.check(Permission::SystemInfo), Gate::Allowed);
}

#[test]
fn audit_log_tracks_policy_changes() {
    let (mgr, _base, _roots) = setup("audit");
    mgr.set_mode(Permission::Clipboard, PermissionMode::Always).unwrap();
    mgr.emergency_stop("nope");
    let log = mgr.recent_audit(10);
    assert!(log.len() >= 2, "expected 2 audit entries, got {}", log.len());
    assert_eq!(log[0].action, "emergency_stop.triggered");
    assert_eq!(log[1].action, "permission.set");
    assert_eq!(log[1].target.as_deref(), Some("clipboard"));
    assert_eq!(log[1].outcome, "always");
}

#[test]
fn allowlist_is_seeded_and_editable() {
    let (mgr, _base, _roots) = setup("allowlist");
    let apps = mgr.app_allowlist();
    assert!(apps.len() >= 10, "default allowlist must be seeded");
    assert!(mgr.is_app_allowed("notepad"));
    assert!(mgr.is_app_allowed("Chrome"));
    assert!(!mgr.is_app_allowed("randomware"));

    let key = mgr
        .add_app("My Tool", "My Tool", Some("C:\\Tools\\mytool.exe"))
        .unwrap();
    assert_eq!(key, "my tool");
    assert!(mgr.is_app_allowed("my tool"));
    assert!(mgr.remove_app("my tool"));
    assert!(!mgr.is_app_allowed("my tool"));

    assert!(mgr.add_app("bad;name", "Bad", None).is_err());
    assert!(mgr.add_app("", "Empty", None).is_err());
}

#[test]
fn app_key_normalization() {
    assert_eq!(normalize_app_key("  NotePad  ").unwrap(), "notepad");
    assert_eq!(normalize_app_key("Visual   Studio Code").unwrap(), "visual studio code");
    assert_eq!(normalize_app_key("vs-code_2").unwrap(), "vs-code_2");
    assert!(normalize_app_key("a/b").is_err());
    assert!(normalize_app_key(&"x".repeat(61)).is_err());
}

#[test]
fn url_policy_allows_only_http_and_https() {
    let (mgr, _base, _roots) = setup("urls");
    assert_eq!(mgr.check_url("example.com").unwrap(), "https://example.com/");
    assert_eq!(mgr.check_url("http://example.com/a?b=1").unwrap(), "http://example.com/a?b=1");
    assert!(mgr.check_url("javascript:alert(1)").is_err());
    assert!(mgr.check_url("file:///C:/Windows/win.ini").is_err());
    assert!(mgr.check_url("chrome://settings").is_err());
    assert!(mgr.check_url("ftp://example.com").is_err());
    assert!(sanitize_url("  ").is_err());
}

#[test]
fn domain_allowlist_restricts_browser_when_enabled() {
    let (mgr, _base, _roots) = setup("domains");
    assert!(!mgr.domain_restricted());
    assert!(mgr.check_url("https://anything.example.org").is_ok());

    mgr.add_domain("https://GitHub.com/user/repo").unwrap();
    mgr.set_domain_restricted(true);
    assert_eq!(mgr.domains(), vec!["github.com".to_string()]);
    assert!(mgr.check_url("https://github.com").is_ok());
    assert!(mgr.check_url("https://docs.github.com/en").is_ok());
    assert!(mgr.check_url("https://evilgithub.com").is_err());
    assert!(mgr.check_url("https://example.com").is_err());
    assert!(mgr.add_domain("not a domain").is_err());

    mgr.set_domain_restricted(false);
    assert!(mgr.check_url("https://example.com").is_ok());
    assert!(mgr.remove_domain("github.com"));
}

#[test]
fn file_policy_read_write_delete() {
    let (mgr, base, roots) = setup("files");
    let doc = roots.documents.join("note.txt");
    std::fs::write(&doc, "hello").unwrap();
    let ws = roots.workspace.clone();
    let desktop = roots.desktop.clone();
    let outside = base.join("outside.txt");
    std::fs::write(&outside, "secret").unwrap();

    // Reads: allowed folders only.
    assert!(mgr.validate_read("{documents}/note.txt").is_ok());
    assert!(mgr.validate_read(&doc.to_string_lossy()).is_ok());
    assert!(mgr.validate_read("{workspace}/../outside.txt").is_err(), ".. must be rejected");
    assert!(mgr.validate_read(&outside.to_string_lossy()).is_err());
    assert!(mgr.validate_read("{documents}/missing.txt").is_err());

    // Writes: allowed folders, safe extensions only.
    let target = mgr.validate_write("{desktop}/sub/plan.txt").unwrap();
    assert_eq!(target, dunce::canonicalize(&desktop).unwrap().join("sub").join("plan.txt"));
    assert!(mgr.validate_write("{workspace}/notes.md").is_ok());
    let err = mgr.validate_write("{desktop}/virus.bat").unwrap_err();
    assert!(err.contains("executable"), "{err}");
    assert!(mgr.validate_write("{desktop}/run.exe").is_err());
    assert!(mgr.validate_write("{desktop}/script.ps1").is_err());
    #[cfg(windows)]
    for name in ["run.exe.", "\"{desktop}/run.exe \"", "run.exe::$DATA", "a.txt:b"] {
        assert!(mgr.validate_write(name).is_err(), "{name}");
    }
    // App-data outside the workspace and system folders are protected.
    assert!(mgr.validate_write("{home}/AppData/NEXUS AI/config.txt").is_err());
    #[cfg(windows)]
    assert!(mgr.validate_write("C:\\Windows\\nexus.txt").is_err());
    #[cfg(not(windows))]
    assert!(mgr.validate_write("/etc/nexus.txt").is_err());
    assert!(mgr.validate_write(&outside.to_string_lossy()).is_err());
    // Relative paths stay inside the workspace.
    let rel = mgr.validate_write("notes.txt").unwrap();
    assert!(rel.starts_with(dunce::canonicalize(&ws).unwrap()));

    // Deletes: allowed folders only, never a top-level root.
    let nested = ws.join("drafts").join("old.txt");
    std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
    std::fs::write(&nested, "x").unwrap();
    assert!(mgr.validate_delete("{workspace}/drafts/old.txt").is_ok());
    assert!(mgr.validate_delete("{workspace}/drafts").is_ok());
    assert!(mgr.validate_delete("{workspace}").is_err());
    assert!(mgr.validate_delete("{desktop}").is_err());
    assert!(mgr.validate_delete(&outside.to_string_lossy()).is_err());
    #[cfg(windows)]
    assert!(mgr.validate_delete("C:\\Windows\\System32\\drivers\\etc\\hosts").is_err());
    #[cfg(not(windows))]
    assert!(mgr.validate_delete("/etc/hosts").is_err());
}

#[test]
fn process_launch_validation_blocks_script_hosts() {
    let dir = temp_dir("launch");
    let good = dir.join("mytool.exe");
    let bad = dir.join("cmd.exe");
    let script = dir.join("note.txt");
    std::fs::write(&good, b"MZ").unwrap();
    std::fs::write(&bad, b"MZ").unwrap();
    std::fs::write(&script, b"x").unwrap();
    // On Linux a program must carry the executable bit (the .txt file must not).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for exe in [&good, &bad] {
            std::fs::set_permissions(exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    assert!(validate_process_launch(&good, &["--flag".into(), "value".into()]).is_ok());
    let err = validate_process_launch(&bad, &[]).unwrap_err();
    assert!(err.contains("script hosts"), "{err}");
    assert!(validate_process_launch(&script, &[]).is_err());
    assert!(validate_process_launch(&dir.join("missing.exe"), &[]).is_err());
    assert!(validate_process_launch(&PathBuf::from("mytool.exe"), &[]).is_err());
    // Metacharacters in a single argument are fine (no shell is used), but
    // newlines and NUL are always rejected.
    assert!(validate_process_launch(&good, &["a&b|c".into()]).is_ok());
    assert!(validate_process_launch(&good, &["line1\nline2".into()]).is_err());
    // Linux shells and interpreters are blocked even though they have no ".exe".
    #[cfg(unix)]
    for name in ["bash", "sh", "python3.12", "sudo"] {
        let path = dir.join(name);
        std::fs::write(&path, b"#!/bin/sh").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(validate_process_launch(&path, &[]).is_err(), "{name} must be blocked");
    }
    assert!(contains_shell_metachars("a && b"));
    assert!(!contains_shell_metachars("plain text"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn expand_tokens_handles_known_folders() {
    let base = temp_dir("tokens");
    let roots = test_roots(&base);
    assert_eq!(nexus_security::expand_tokens("{downloads}/a.txt", &roots), roots.downloads.join("a.txt"));
    assert_eq!(nexus_security::expand_tokens("{WORKSPACE}/x", &roots), roots.workspace.join("x"));
    assert_eq!(nexus_security::expand_tokens("~/notes", &roots), roots.home.join("notes"));
    assert_eq!(nexus_security::expand_tokens("{desktop}", &roots), roots.desktop);
    let _ = std::fs::remove_dir_all(&base);
}
