mod audit;

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: repodrift [path] [--json]");
        println!("Checks markdown docs for missing backticked file paths, version/tag drift and unpinned workflow actions.");
        return;
    }

    let mut json_out = false;
    let mut target: Option<PathBuf> = None;
    for arg in &args {
        if arg == "--json" {
            json_out = true;
        } else if target.is_none() && !arg.starts_with('-') {
            target = Some(PathBuf::from(arg));
        } else {
            eprintln!("repodrift: unexpected argument: {arg}");
            std::process::exit(2);
        }
    }

    let repo_path = target.unwrap_or_else(|| PathBuf::from("."));
    if !repo_path.is_dir() {
        eprintln!("repodrift: not a directory: {}", repo_path.display());
        std::process::exit(2);
    }
    let report = audit::run_audit(&repo_path);

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&report)
                .unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"))
        );
    } else {
        print!("{}", report.format_text());
    }

    if report.error_count() > 0 {
        std::process::exit(1);
    }
}
