//! CLI for the legacy `account` -> `default` scope migration dry-run / apply.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use nio_store::scope_migration::migrate_legacy_scope;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(database) = args.next() else {
        eprintln!("用法: scope-migrate <db_path> [--apply]");
        return ExitCode::from(2);
    };
    let mut apply = false;
    for arg in args {
        if arg == "--apply" {
            apply = true;
        } else {
            eprintln!("未知参数: {arg}");
            return ExitCode::from(2);
        }
    }
    match migrate_legacy_scope(&PathBuf::from(database), apply) {
        Ok(report) => {
            match serde_json::to_string_pretty(&report) {
                Ok(body) => println!("{body}"),
                Err(err) => {
                    eprintln!("无法序列化报告: {err}");
                    return ExitCode::from(1);
                }
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(1)
        }
    }
}
