//! Read-only MCP JSON inventory. Never executes servers or prints config values.
use crate::guard;
use anyhow::{ensure, Result};
use serde::Serialize;
use serde_json::Value;
use std::{io::ErrorKind, path::Path};

#[derive(Debug, Serialize)]
struct Server {
    index: usize,
    transport: &'static str,
    issues: Vec<&'static str>,
}
#[derive(Debug, Serialize)]
struct Report {
    file: String,
    status: &'static str,
    servers: Vec<Server>,
}

fn servers(value: &Value) -> Option<&serde_json::Map<String, Value>> {
    value.as_object()?.get("mcpServers")?.as_object()
}

fn validate(value: &Value) -> Result<Vec<Server>> {
    ensure!(value.is_object(), "invalid MCP JSON structure");
    let entries = servers(value).ok_or_else(|| anyhow::anyhow!("missing mcpServers object"))?;
    ensure!(entries.len() <= 1024, "too many MCP server definitions");
    Ok(entries
        .values()
        .enumerate()
        .map(|(index, value)| {
            let mut issues = Vec::new();
            let Some(object) = value.as_object() else {
                return Server {
                    index,
                    transport: "unknown",
                    issues: vec!["server_not_object"],
                };
            };
            let command = object.get("command");
            let url = object.get("url");
            let transport = match (command, url) {
                (Some(_), None) => "stdio",
                (None, Some(_)) => "http",
                _ => "unknown",
            };
            if transport == "unknown" {
                issues.push("expected_one_command_or_url");
            }
            if command.is_some_and(|v| v.as_str().is_none_or(|s| s.trim().is_empty())) {
                issues.push("invalid_command");
            }
            if url.is_some_and(|v| {
                v.as_str().is_none_or(|s| {
                    let rest = s
                        .strip_prefix("https://")
                        .or_else(|| s.strip_prefix("http://"));
                    rest.is_none_or(|s| {
                        s.is_empty() || s.starts_with('/') || s.chars().any(char::is_whitespace)
                    })
                })
            }) {
                issues.push("invalid_http_url");
            }
            if object.get("args").is_some_and(|v| {
                v.as_array()
                    .is_none_or(|a| a.iter().any(|v| !v.is_string()))
            }) {
                issues.push("invalid_args");
            }
            for field in ["env", "headers"] {
                if object.get(field).is_some_and(|v| {
                    v.as_object()
                        .is_none_or(|m| m.values().any(|v| !v.is_string()))
                }) {
                    issues.push(if field == "env" {
                        "invalid_env"
                    } else {
                        "invalid_headers"
                    });
                }
            }
            if object.get("disabled").is_some_and(|v| !v.is_boolean()) {
                issues.push("invalid_disabled");
            }
            if let Some(kind) = object.get("type") {
                let valid = match kind.as_str() {
                    Some("stdio") => transport == "stdio",
                    Some("http" | "sse" | "streamable-http") => transport == "http",
                    _ => false,
                };
                if !valid {
                    issues.push("invalid_or_conflicting_type");
                }
            }
            Server {
                index,
                transport,
                issues,
            }
        })
        .collect())
}

fn inspect(root: &Path, relative: &str) -> Report {
    let mut report = Report {
        file: relative.to_owned(),
        status: "unreadable_or_blocked",
        servers: Vec::new(),
    };
    let mut current = root.to_owned();
    for part in Path::new(relative).components() {
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                report.status = "missing";
                return report;
            }
            Err(_) => return report,
            Ok(meta) if guard::linked(&meta) => {
                report.status = "linked_skipped";
                return report;
            }
            Ok(_) => {}
        }
    }
    let Ok(bytes) = guard::small_file(&current, 1024 * 1024) else {
        return report;
    };
    // Never forward parser errors: they may contain private input.
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        report.status = "invalid_json";
        return report;
    };
    if value.get("mcpServers").is_none() && value.is_object() {
        report.status = "no_top_level_mcp_servers";
        return report;
    }
    match validate(&value) {
        Ok(entries) => {
            report.servers = entries;
            report.status = "inspected";
        }
        Err(_) => report.status = "invalid_structure",
    }
    report
}

pub fn run(directory: Option<&Path>) -> Result<()> {
    let selected = match directory {
        Some(path) => path.to_owned(),
        None => crate::storage_scan::home()?,
    };
    let root = guard::directory(&selected)?;
    let reports: Vec<_> = [".mcp.json", ".claude.json", ".pi/agent/mcp.json"]
        .iter()
        .map(|relative| inspect(&root, relative))
        .collect();
    crate::output::json(&serde_json::json!({
        "scope": "top_level_mcpServers_json_only",
        "readOnly": true,
        "runtimeCompatibilityVerified": false,
        "unsupported": ["codex_config_toml", "nested_project_scopes", "runtime_extensions"],
        "files": reports,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_transport_and_types_without_exposing_values() {
        let input = json!({"mcpServers": {
            "private-server": {"command":"secret-program", "args":["secret-token"], "env":{"TOKEN":"secret-value"}},
            "remote": {"url":"https://example.invalid/private?token=secret-url", "headers":{"Authorization":"secret-header"}},
            "broken": {"command":"", "url":"file:///private", "args":[42], "env":{"X":true}}
        }});
        let output = serde_json::to_string(&validate(&input).unwrap()).unwrap();
        for secret in [
            "private-server",
            "secret-program",
            "secret-token",
            "secret-value",
            "secret-url",
            "secret-header",
        ] {
            assert!(!output.contains(secret));
        }
        let reports = validate(&input).unwrap();
        assert!(reports
            .iter()
            .any(|r| r.transport == "stdio" && r.issues.is_empty()));
        assert!(reports
            .iter()
            .any(|r| r.transport == "http" && r.issues.is_empty()));
        assert!(reports
            .iter()
            .any(|r| r.issues.contains(&"invalid_args") && r.issues.contains(&"invalid_env")));
        assert!(validate(&json!({"mcpServers":[]})).is_err());
    }

    #[test]
    fn inventory_is_bounded_read_only_and_sanitizes_parse_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".mcp.json");
        let bytes = b"{\"private-secret\": invalid}";
        std::fs::write(&path, bytes).unwrap();
        let report = inspect(dir.path(), ".mcp.json");
        assert_eq!(report.status, "invalid_json");
        assert!(!serde_json::to_string(&report)
            .unwrap()
            .contains("private-secret"));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        std::fs::write(&path, vec![b' '; 1024 * 1024 + 1]).unwrap();
        assert_eq!(
            inspect(dir.path(), ".mcp.json").status,
            "unreadable_or_blocked"
        );
        assert_eq!(inspect(dir.path(), ".claude.json").status, "missing");
    }

    #[test]
    fn nested_links_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), dir.path().join(".pi")).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(outside.path(), dir.path().join(".pi")).unwrap();
        assert_eq!(
            inspect(dir.path(), ".pi/agent/mcp.json").status,
            "linked_skipped"
        );
    }
}
