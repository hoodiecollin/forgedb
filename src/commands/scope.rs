use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::commands::tenant;
use crate::error::{CliError, Result};

pub const DEFAULT_DATA_DIR: &str = "data";

pub struct Flags {
    pub data_dir: Option<String>,
    pub tenant: Option<String>,
    pub all_tenants: bool,
}

pub struct Target {
    pub tenant: Option<String>,
    pub dir: PathBuf,
}

pub enum Resolved {
    One(Target),
    AllTenants { root: PathBuf, targets: Vec<Target> },
}

impl Flags {
    pub fn resolve(self, tenant_root: impl FnOnce() -> Result<PathBuf>) -> Result<Resolved> {
        if let Some(dir) = self.data_dir {
            return Ok(Resolved::One(Target {
                tenant: None,
                dir: dir.into(),
            }));
        }
        if let Some(name) = self.tenant {
            let root = tenant_root()?;
            let dir = tenant::existing_dir(&root, &name)?;
            return Ok(Resolved::One(Target {
                tenant: Some(name),
                dir,
            }));
        }
        if self.all_tenants {
            let root = tenant_root()?;
            let names = tenant::names(&root)?;
            if names.is_empty() {
                return Err(CliError::Other(format!(
                    "--all-tenants found no tenants under {}; create one with `forgedb tenant create <name>`",
                    root.display()
                )));
            }
            let targets = names
                .into_iter()
                .map(|name| Target {
                    dir: root.join(&name),
                    tenant: Some(name),
                })
                .collect();
            return Ok(Resolved::AllTenants { root, targets });
        }
        Ok(Resolved::One(Target {
            tenant: None,
            dir: DEFAULT_DATA_DIR.into(),
        }))
    }
}

fn print_header(target: &Target) {
    if let Some(name) = &target.tenant {
        println!("\n=== tenant {name} ({}) ===", target.dir.display());
    }
}

fn tenants_failed(failed: &[String], total: usize) -> CliError {
    CliError::Other(format!(
        "{} of {total} tenant(s) failed: {}",
        failed.len(),
        failed.join(", ")
    ))
}

pub fn run_text(resolved: &Resolved, mut run: impl FnMut(&Target) -> Result<()>) -> Result<()> {
    match resolved {
        Resolved::One(target) => {
            print_header(target);
            run(target)
        }
        Resolved::AllTenants { targets, .. } => {
            let mut failed = Vec::new();
            for target in targets {
                print_header(target);
                if let Err(e) = run(target) {
                    let name = target.tenant.clone().unwrap_or_default();
                    eprintln!("error: tenant {name}: {e}");
                    failed.push(name);
                }
            }
            if failed.is_empty() {
                Ok(())
            } else {
                Err(tenants_failed(&failed, targets.len()))
            }
        }
    }
}

#[derive(Serialize)]
struct TenantResult<'a, T: Serialize> {
    tenant: &'a str,
    dir: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn to_json<T: Serialize>(value: &T) -> Result<String> {
    serde_json::to_string_pretty(value).map_err(|e| CliError::Other(e.to_string()))
}

pub fn run_json<T: Serialize>(
    resolved: &Resolved,
    mut collect: impl FnMut(&Path) -> Result<T>,
) -> Result<()> {
    match resolved {
        Resolved::One(target) => {
            let value = collect(&target.dir)?;
            println!("{}", to_json(&value)?);
            Ok(())
        }
        Resolved::AllTenants { targets, .. } => {
            let mut failed = Vec::new();
            let mut results = Vec::new();
            for target in targets {
                let name = target.tenant.as_deref().unwrap_or_default();
                let (result, error) = match collect(&target.dir) {
                    Ok(value) => (Some(value), None),
                    Err(e) => {
                        failed.push(name.to_string());
                        (None, Some(e.to_string()))
                    }
                };
                results.push(TenantResult {
                    tenant: name,
                    dir: target.dir.display().to_string(),
                    result,
                    error,
                });
            }
            println!("{}", to_json(&results)?);
            if failed.is_empty() {
                Ok(())
            } else {
                Err(tenants_failed(&failed, targets.len()))
            }
        }
    }
}
