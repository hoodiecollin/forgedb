use crate::commands::compact::format_bytes;
use crate::commands::scope::{self, Resolved};
use crate::error::CliError;
use std::path::{Path, PathBuf};

pub struct CreateOptions {
    pub data: Resolved,
    pub output: Option<PathBuf>,
    pub incremental: bool,
    pub base: Option<PathBuf>,
}

pub struct RestoreOptions {
    pub archives: Vec<PathBuf>,
    pub output: PathBuf,
    pub overwrite: bool,
}

pub struct ListOptions {
    pub archive: PathBuf,
    pub json: bool,
}

fn map_err(e: forgedb_backup::BackupError) -> CliError {
    CliError::Backup(e.to_string())
}

pub const DEFAULT_ARCHIVE: &str = "backup.forgebk";
pub const DEFAULT_ARCHIVE_DIR: &str = "backups";

fn resolved(path: &Path) -> Option<PathBuf> {
    let absolute = std::path::absolute(path).ok()?;
    let mut existing = absolute.as_path();
    let mut missing = Vec::new();
    loop {
        if let Ok(found) = existing.canonicalize() {
            return Some(missing.iter().rev().fold(found, |acc, part| acc.join(part)));
        }
        missing.push(existing.file_name()?.to_owned());
        existing = existing.parent()?;
    }
}

fn same_place(a: &Path, b: &Path) -> bool {
    matches!((resolved(a), resolved(b)), (Some(a), Some(b)) if a == b)
}

fn inside(path: &Path, root: &Path) -> bool {
    matches!((resolved(path), resolved(root)), (Some(path), Some(root)) if path.starts_with(&root))
}

pub fn create(opts: CreateOptions) -> Result<(), CliError> {
    if opts.incremental && opts.base.is_none() {
        return Err(CliError::Backup(
            "--incremental requires --base <archive> (the base or prior delta to build on)"
                .to_string(),
        ));
    }
    let base = if opts.incremental { opts.base } else { None };

    match &opts.data {
        Resolved::One(_) => {
            let archive = opts.output.unwrap_or_else(|| DEFAULT_ARCHIVE.into());
            scope::run_text(&opts.data, |target| {
                create_one(&target.dir, &archive, base.as_deref())
            })
        }
        Resolved::AllTenants { root, .. } => {
            let out_dir = opts.output.unwrap_or_else(|| DEFAULT_ARCHIVE_DIR.into());
            if out_dir.exists() && !out_dir.is_dir() {
                return Err(CliError::Backup(format!(
                    "with --all-tenants, --output names a directory that receives one <tenant>.forgebk per tenant; {} is a file",
                    out_dir.display()
                )));
            }
            if inside(&out_dir, root) {
                return Err(CliError::Backup(format!(
                    "--output {} is inside the tenant root {}; every directory there is read as a tenant, so put the archives somewhere else",
                    out_dir.display(),
                    root.display()
                )));
            }
            if let Some(base) = &base {
                if !base.is_dir() {
                    return Err(CliError::Backup(format!(
                        "with --all-tenants, --base names the directory of an earlier --all-tenants backup (one <tenant>.forgebk per tenant); {} is not a directory",
                        base.display()
                    )));
                }
                if same_place(base, &out_dir) {
                    return Err(CliError::Backup(format!(
                        "--base and --output are both {}; the incremental archives would overwrite the base archives they extend",
                        out_dir.display()
                    )));
                }
            }
            std::fs::create_dir_all(&out_dir)?;
            scope::run_text(&opts.data, |target| {
                let file = format!("{}.forgebk", target.tenant.as_deref().unwrap_or_default());
                let tenant_base = base.as_ref().map(|dir| dir.join(&file));
                create_one(&target.dir, &out_dir.join(&file), tenant_base.as_deref())
            })
        }
    }
}

fn create_one(data_dir: &Path, archive: &Path, base: Option<&Path>) -> Result<(), CliError> {
    let (summary, kind) = match base {
        Some(base) => (
            forgedb_backup::create_incremental(data_dir, base, archive).map_err(map_err)?,
            "Incremental backup",
        ),
        None => (
            forgedb_backup::create(data_dir, archive).map_err(map_err)?,
            "Backup",
        ),
    };

    println!("\n✓ {} created: {}\n", kind, summary.archive_path.display());
    println!("{:<24} {:>12} {:>10}", "Model", "Rows", "Epoch");
    println!("{}", "=".repeat(48));
    for m in &summary.models {
        println!(
            "{:<24} {:>12} {:>10}",
            m.dir, m.row_count, m.compaction_epoch
        );
    }
    println!("{}", "=".repeat(48));
    println!(
        "{} model(s), {} of {}",
        summary.models.len(),
        format_bytes(summary.total_bytes),
        if base.is_some() {
            "appended-tail data"
        } else {
            "committed data"
        }
    );
    Ok(())
}

pub fn restore(opts: RestoreOptions) -> Result<(), CliError> {
    let summary = forgedb_backup::restore_chain(&opts.archives, &opts.output, opts.overwrite)
        .map_err(map_err)?;

    println!("\n✓ Restored to: {}\n", summary.out_dir.display());
    if opts.archives.len() > 1 {
        println!(
            "Applied {} archive(s) (1 base + {} incremental).",
            opts.archives.len(),
            opts.archives.len() - 1
        );
    }
    println!("{:<24} {:>12}", "Model", "Rows");
    println!("{}", "=".repeat(38));
    for m in &summary.models {
        println!("{:<24} {:>12}", m.dir, m.row_count);
    }
    println!("{}", "=".repeat(38));
    println!(
        "{} model(s), {} restored",
        summary.models.len(),
        format_bytes(summary.total_bytes)
    );
    Ok(())
}

pub fn list(opts: ListOptions) -> Result<(), CliError> {
    let header = forgedb_backup::read_header(&opts.archive).map_err(map_err)?;

    if opts.json {
        let json =
            serde_json::to_string_pretty(&header).map_err(|e| CliError::Backup(e.to_string()))?;
        println!("{}", json);
        return Ok(());
    }

    println!("\nArchive: {}", opts.archive.display());
    println!("Container version: {}", header.container_version);
    if header.is_incremental() {
        print!("Kind: incremental (chain sequence {}", header.sequence);
        if let Some(base) = &header.base {
            print!(", base sequence {}", base.sequence);
        }
        println!(")");
    } else {
        println!("Kind: full base (chain sequence 0)");
    }
    if !header.chain_id.is_empty() {
        println!("Chain id: {}", header.chain_id);
    }
    println!();
    println!(
        "{:<24} {:>10} {:>10} {:>8} {:>8}",
        "Model", "Rows", "Epoch", "SchemaV", "EngineV"
    );
    println!("{}", "=".repeat(65));
    for m in &header.models {
        println!(
            "{:<24} {:>10} {:>10} {:>8} {:>8}",
            m.dir, m.row_count, m.compaction_epoch, m.schema_version, m.engine_version
        );
    }
    Ok(())
}
