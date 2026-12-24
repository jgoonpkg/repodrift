use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AuditFinding {
    pub severity: Severity,
    pub kind: String,
    pub file: String,
    pub line: usize,
    pub reference: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditReport {
    pub repo: String,
    pub docs_scanned: usize,
    pub paths_checked: usize,
    pub findings: Vec<AuditFinding>,
}

impl AuditReport {
    pub fn error_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Warning)
            .count()
    }

    pub fn format_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "Audit: {} ({} docs scanned, {} path refs checked)\n",
            self.repo, self.docs_scanned, self.paths_checked
        ));
        if self.findings.is_empty() && self.docs_scanned == 0 {
            out.push_str(
                "  No docs found, so no doc paths were checked. No version/pin drift found.\n",
            );
            return out;
        }
        if self.findings.is_empty() {
            out.push_str("  OK — no doc/path/version/pin drift detected.\n");
            return out;
        }
        for f in &self.findings {
            let sev = match f.severity {
                Severity::Error => "ERROR",
                Severity::Warning => "WARN ",
            };
            out.push_str(&format!(
                "  [{sev}] {}:{} ({}) — {}\n",
                f.file, f.line, f.kind, f.message
            ));
        }
        out.push_str(&format!(
            "Summary: {} error(s), {} warning(s)\n",
            self.error_count(),
            self.warning_count()
        ));
        out
    }
}

pub fn run_audit(repo_root: &Path) -> AuditReport {
    let root = repo_root
        .canonicalize()
        .unwrap_or_else(|_| repo_root.to_path_buf());
    let mut findings = Vec::new();
    let mut docs = Vec::new();

    for name in ["README.md", "CONTRIBUTING.md", "ARCHITECTURE.md"] {
        let p = root.join(name);
        if p.is_file() {
            docs.push(p);
        }
    }
    let docs_dir = root.join("docs");
    if docs_dir.is_dir() {
        collect_markdown_files(&docs_dir, &mut docs);
    }
    docs.sort();

    let basenames = collect_repo_basenames(&root);
    let mut paths_checked = 0usize;
    let mut seen_missing = HashSet::new();

    for doc in &docs {
        let rel_doc = doc
            .strip_prefix(&root)
            .unwrap_or(doc)
            .to_string_lossy()
            .to_string();
        let content = match fs::read(doc) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) => {
                findings.push(AuditFinding {
                    severity: Severity::Error,
                    kind: "unreadable_doc".to_string(),
                    file: rel_doc.clone(),
                    line: 1,
                    reference: rel_doc.clone(),
                    message: format!("could not be read: {e}"),
                });
                continue;
            }
        };
        let doc_dir = doc.parent().unwrap_or(&root);
        let mut fence: Option<&str> = None;
        for (idx, line) in content.lines().enumerate() {
            let trimmed = line.trim_start();
            if let Some(open) = fence {
                // Only a bare run of the same character, at least as long, closes a fence.
                let run = fence_run(trimmed);
                if run.starts_with(open) && trimmed[run.len()..].trim().is_empty() {
                    fence = None;
                }
                continue;
            }
            let run = fence_run(trimmed);
            // Backticks after a backtick run mean inline code, not a fence.
            if run.len() >= 3 && !(run.starts_with('`') && trimmed[run.len()..].contains('`')) {
                fence = Some(run);
                continue;
            }
            for token in extract_backtick_tokens(line) {
                let Some(candidate) = normalize_path_candidate(&token) else {
                    continue;
                };
                paths_checked += 1;
                let exists = if candidate.contains('/') {
                    let direct = root.join(&candidate).exists();
                    let stripped = candidate
                        .trim_end_matches('/')
                        .split(':')
                        .next()
                        .unwrap_or(&candidate);
                    direct || root.join(stripped).exists() || doc_dir.join(stripped).exists()
                } else {
                    basenames.contains(&candidate) || root.join(&candidate).exists()
                };
                if !exists {
                    let key = (rel_doc.clone(), idx + 1, candidate.clone());
                    if seen_missing.insert(key) {
                        findings.push(AuditFinding {
                            severity: Severity::Error,
                            kind: "missing_path".to_string(),
                            file: rel_doc.clone(),
                            line: idx + 1,
                            reference: candidate.clone(),
                            message: format!("references missing path `{candidate}`"),
                        });
                    }
                }
            }
        }
    }

    check_versions_and_tags(&root, &mut findings);
    check_workflow_pins(&root, &mut findings);

    AuditReport {
        repo: root.to_string_lossy().to_string(),
        docs_scanned: docs.len(),
        paths_checked,
        findings,
    }
}

fn collect_markdown_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_markdown_files(&p, out);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        {
            out.push(p);
        }
    }
}

fn collect_repo_basenames(root: &Path) -> HashSet<String> {
    let mut names = HashSet::new();
    if let Ok(output) = Command::new("git")
        .args(["ls-files"])
        .current_dir(root)
        .output()
    {
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines() {
                if let Some(name) = Path::new(line).file_name().and_then(|s| s.to_str()) {
                    names.insert(name.to_string());
                }
                for part in line.split('/') {
                    if !part.is_empty() {
                        names.insert(part.to_string());
                    }
                }
            }
            return names;
        }
    }
    walk_basenames_fallback(root, &mut names, 0);
    names
}

fn walk_basenames_fallback(dir: &Path, names: &mut HashSet<String>, depth: usize) {
    if depth > 6 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(name.as_str(), ".git" | "target" | ".venv" | "node_modules") {
            continue;
        }
        names.insert(name);
        let p = entry.path();
        if p.is_dir() {
            walk_basenames_fallback(&p, names, depth + 1);
        }
    }
}

/// The run of backticks or tildes that starts `line`, or "" if there is none.
fn fence_run(line: &str) -> &str {
    let Some(c) = line.chars().next().filter(|c| matches!(c, '`' | '~')) else {
        return "";
    };
    &line[..line.len() - line.trim_start_matches(c).len()]
}

fn extract_backtick_tokens(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else {
            break;
        };
        let inner = after[..end].trim();
        if !inner.is_empty() {
            tokens.push(inner.to_string());
        }
        rest = &after[end + 1..];
    }
    tokens
}

fn normalize_path_candidate(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty()
        || s.contains(' ')
        || s.contains('\t')
        || s.contains("://")
        || s.contains('*')
        || s.contains('?')
        || s.contains('<')
        || s.contains('>')
        || s.contains('{')
        || s.contains('}')
        || s.contains('(')
        || s.contains(')')
        || s.contains('=')
        || s.contains('$')
        || s.contains("::")
        || s.starts_with('-')
        || s.starts_with('/')
        || s.starts_with('~')
        || s.starts_with('#')
    {
        return None;
    }
    let cleaned = s.strip_prefix("./").unwrap_or(s);
    if cleaned.is_empty() || cleaned.starts_with("..") {
        return None;
    }

    // Explicit directory-like paths (e.g. `app/`, `bin/`, `src/tui.rs`)
    if cleaned.contains('/') {
        let first_seg = cleaned.split('/').next().unwrap_or("");
        // Skip MIME types or fractional expressions like `16/32`, `text/markdown`, `v1/chat/completions`
        if matches!(
            first_seg,
            "v1" | "v2" | "api" | "text" | "application" | "image" | "audio" | "video"
        ) || first_seg.chars().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        let no_line = strip_line_suffix(cleaned);
        if no_line.is_empty() {
            return None;
        }
        return Some(no_line.to_string());
    }

    // Bare filenames with a known source/config extension
    let no_line = strip_line_suffix(cleaned);
    let lower = no_line.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "llama.cpp"
            | "whisper.cpp"
            | "ggml.cpp"
            | "node.js"
            | "next.js"
            | "nuxt.js"
            | "vue.js"
            | "react.js"
            | "express.js"
            | "three.js"
            | "chart.js"
            | "bun.sh"
    ) {
        return None;
    }
    let ext = Path::new(no_line)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    if matches!(
        ext.as_str(),
        "rs" | "py"
            | "swift"
            | "sh"
            | "md"
            | "toml"
            | "json"
            | "jsonc"
            | "yml"
            | "yaml"
            | "plist"
            | "txt"
            | "js"
            | "ts"
            | "go"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "metal"
    ) {
        Some(no_line.to_string())
    } else {
        None
    }
}

fn strip_line_suffix(s: &str) -> &str {
    if let Some((path_part, rest)) = s.rsplit_once(':') {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            return path_part;
        }
    }
    s
}

fn check_versions_and_tags(root: &Path, findings: &mut Vec<AuditFinding>) {
    let cargo_ver = read_cargo_version(&root.join("Cargo.toml"));
    let plist_ver = read_plist_short_version(&root.join("assets/Info.plist"));

    if let (Some((c_ver, c_line)), Some((p_ver, p_line))) = (&cargo_ver, &plist_ver) {
        if c_ver != p_ver {
            findings.push(AuditFinding {
                severity: Severity::Error,
                kind: "version_mismatch".to_string(),
                file: "assets/Info.plist".to_string(),
                line: *p_line,
                reference: p_ver.clone(),
                message: format!(
                    "CFBundleShortVersionString `{p_ver}` differs from Cargo.toml:{c_line} `{c_ver}`"
                ),
            });
        }
    }

    if let Some((c_ver, c_line)) = cargo_ver {
        let tag = format!("v{c_ver}");
        if let Some(tag_sha) = git_stdout(root, &["rev-parse", "--short", &tag]) {
            if let Some(count_str) =
                git_stdout(root, &["rev-list", "--count", &format!("{tag}..HEAD")])
            {
                if let Ok(ahead) = count_str.parse::<usize>() {
                    if ahead > 0 {
                        findings.push(AuditFinding {
                            severity: Severity::Warning,
                            kind: "tag_behind_head".to_string(),
                            file: "Cargo.toml".to_string(),
                            line: c_line,
                            reference: tag.clone(),
                            message: format!(
                                "version `{c_ver}` matches tag `{tag}` ({tag_sha}), which is {ahead} commit(s) behind HEAD"
                            ),
                        });
                    }
                }
            }
        }
    }
}

fn check_workflow_pins(root: &Path, findings: &mut Vec<AuditFinding>) {
    let Ok(entries) = fs::read_dir(root.join(".github/workflows")) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("yml" | "yaml")))
        .collect();
    files.sort();

    for path in files {
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy();
        for (idx, line) in content.lines().enumerate() {
            let t = line.trim_start();
            let t = t.strip_prefix("- ").map_or(t, str::trim_start);
            let Some(value) = t.strip_prefix("uses:") else {
                continue;
            };
            let value = value.split(" #").next().unwrap_or("");
            let value = value.trim().trim_matches(['"', '\'']);
            if value.is_empty() || value.starts_with("./") || is_pinned(value) {
                continue;
            }
            findings.push(AuditFinding {
                severity: Severity::Warning,
                kind: "unpinned_action".to_string(),
                file: rel.to_string(),
                line: idx + 1,
                reference: value.to_string(),
                message: format!("`{value}` is not pinned to a commit SHA or image digest"),
            });
        }
    }
}

fn is_pinned(uses: &str) -> bool {
    if uses.starts_with("docker://") {
        return uses.contains("@sha256:");
    }
    uses.rsplit_once('@')
        .is_some_and(|(_, r)| r.len() == 40 && r.chars().all(|c| c.is_ascii_hexdigit()))
}

fn read_cargo_version(path: &Path) -> Option<(String, usize)> {
    let content = fs::read_to_string(path).ok()?;
    let mut in_package = false;
    for (idx, line) in content.lines().enumerate() {
        let t = line.trim();
        if t.starts_with('[') {
            in_package = t == "[package]";
            continue;
        }
        if in_package && t.starts_with("version") {
            let (_, rhs) = t.split_once('=')?;
            let ver = rhs.trim().trim_matches('"').trim_matches('\'');
            if !ver.is_empty() {
                return Some((ver.to_string(), idx + 1));
            }
        }
    }
    None
}

fn read_plist_short_version(path: &Path) -> Option<(String, usize)> {
    let content = fs::read_to_string(path).ok()?;
    let lines: Vec<&str> = content.lines().collect();
    for (idx, line) in lines.iter().enumerate() {
        if line.contains("CFBundleShortVersionString") {
            if let Some(next) = lines.get(idx + 1) {
                let start = next.find("<string>")? + "<string>".len();
                let end = next[start..].find("</string>")? + start;
                let ver = next[start..end].trim();
                if !ver.is_empty() {
                    return Some((ver.to_string(), idx + 2));
                }
            }
        }
    }
    None
}

fn git_stdout(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_path_candidate_filters_noise() {
        assert_eq!(
            normalize_path_candidate("app/search_tool.py"),
            Some("app/search_tool.py".to_string())
        );
        assert_eq!(
            normalize_path_candidate("src/tui.rs:125"),
            Some("src/tui.rs".to_string())
        );
        assert_eq!(
            normalize_path_candidate("./README.md"),
            Some("README.md".to_string())
        );
        assert_eq!(normalize_path_candidate("http://127.0.0.1:8080/v1"), None);
        assert_eq!(normalize_path_candidate("/Users/admin/local-ai"), None);
        assert_eq!(
            normalize_path_candidate("~/.config/local-ai/stack.json"),
            None
        );
        assert_eq!(normalize_path_candidate("v1/chat/completions"), None);
        assert_eq!(normalize_path_candidate("text/markdown"), None);
        assert_eq!(normalize_path_candidate("cargo test --lib"), None);
        assert_eq!(normalize_path_candidate("--audit"), None);
        assert_eq!(normalize_path_candidate("llama.cpp"), None);
        assert_eq!(normalize_path_candidate("node.js"), None);
    }

    #[test]
    fn test_workflow_pins() {
        let dir = std::env::temp_dir().join(format!("repodrift_pins_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".github/workflows")).unwrap();
        let sha = "3d3c42e5aac5ba805825da76410c181273ba90b1";
        fs::write(
            dir.join(".github/workflows/ci.yml"),
            format!(
                "- uses: actions/checkout@{sha} # v7\n\
                 - uses: actions/checkout@v7\n\
                 uses: ./.github/workflows/x.yml\n\
                 - uses: \"owner/quoted@{sha}\"\n\
                 - uses: docker://alpine:3\n\
                 - uses: docker://alpine@sha256:abc\n\
                 - run: echo uses: foo@v1\n"
            ),
        )
        .unwrap();

        let report = run_audit(&dir);
        let _ = fs::remove_dir_all(&dir);

        let lines: Vec<usize> = report.findings.iter().map(|f| f.line).collect();
        assert_eq!(lines, [2, 5]);
        assert_eq!(report.error_count(), 0);
    }

    /// Audits a repo holding `docs/guide.md` and `docs/img/a.png`; returns the missing paths.
    fn missing_in_guide(name: &str, guide: &[u8]) -> Vec<String> {
        let dir = std::env::temp_dir().join(format!("repodrift_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("docs/img")).unwrap();
        fs::write(dir.join("docs/img/a.png"), "x").unwrap();
        fs::write(dir.join("docs/guide.md"), guide).unwrap();
        let report = run_audit(&dir);
        let _ = fs::remove_dir_all(&dir);
        report.findings.into_iter().map(|f| f.reference).collect()
    }

    #[test]
    fn test_paths_relative_to_the_doc() {
        let missing = missing_in_guide("relative", b"`img/a.png` `img/gone.png`\n");
        assert_eq!(missing, ["img/gone.png"]);
    }

    #[test]
    fn test_non_utf8_doc_is_still_checked() {
        let missing = missing_in_guide("utf8", b"bad \xff byte, `src/gone.rs`\n");
        assert_eq!(missing, ["src/gone.rs"]);
    }

    #[test]
    fn test_nested_and_inline_fences() {
        let missing = missing_in_guide(
            "fences",
            b"````\n```\n`src/a.rs`\n```\n`src/b.rs`\n````\n```inline``` text\n`src/gone.rs`\n",
        );
        assert_eq!(missing, ["src/gone.rs"]);
    }

    #[test]
    fn test_no_docs_is_not_reported_ok() {
        let report = AuditReport {
            repo: String::new(),
            docs_scanned: 0,
            paths_checked: 0,
            findings: Vec::new(),
        };
        assert!(!report.format_text().contains("OK"));
    }

    #[test]
    fn test_extract_backtick_tokens() {
        let line = "See `src/main.rs` and `app/missing.py` (skip ```fence```).";
        let tokens = extract_backtick_tokens(line);
        assert_eq!(tokens[0], "src/main.rs");
        assert_eq!(tokens[1], "app/missing.py");
    }

    #[test]
    fn test_audit_detects_missing_path_and_version_mismatch() {
        let dir = std::env::temp_dir().join(format!("km_audit_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("assets")).unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(
            dir.join("README.md"),
            "Entry: `src/main.rs`\nDeleted: `src/gone.rs`\n",
        )
        .unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"1.2.0\"\n",
        )
        .unwrap();
        fs::write(
            dir.join("assets/Info.plist"),
            "<plist><dict>\n<key>CFBundleShortVersionString</key>\n<string>1.1.0</string>\n</dict></plist>\n",
        )
        .unwrap();

        let report = run_audit(&dir);
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(report.docs_scanned, 1);
        assert_eq!(report.error_count(), 2);
        assert!(report
            .findings
            .iter()
            .any(|f| f.kind == "missing_path" && f.reference == "src/gone.rs" && f.line == 2));
        assert!(report
            .findings
            .iter()
            .any(|f| f.kind == "version_mismatch" && f.file == "assets/Info.plist"));
    }
}
