//! Keep Cargo outputs for different MIY checkouts separate, even with a shared
//! target directory. The generated crates have the same package and binary names.
use crate::app_cli;
use anyhow::{Result, ensure};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
pub(super) struct ProjectCargo {
    pub target_directory: PathBuf,
    build_directory: PathBuf,
}

impl ProjectCargo {
    pub(super) fn current() -> Result<Self> {
        let metadata =
            app_cli::output("cargo", &["metadata", "--format-version", "1", "--no-deps"])?;
        let layout: Self = serde_json::from_str(&metadata)?;
        layout.scoped(
            &std::env::current_dir()?,
            &crate::agent_tools::project_fingerprint()?,
        )
    }

    fn scoped(self, project: &Path, fingerprint: &str) -> Result<Self> {
        let local = project.join("target");
        let scope = |path: PathBuf| -> Result<PathBuf> {
            ensure!(path.is_absolute(), "cargo_directory_unavailable");
            if path == local && !path.is_symlink() {
                return Ok(path);
            }
            // Keep the selected disk and Cargo's separation of intermediate
            // and final artifacts. Never reuse an unscoped external artifact.
            Ok(path.join("miy").join(&fingerprint[..32]))
        };
        Ok(Self {
            target_directory: scope(self.target_directory)?,
            build_directory: scope(self.build_directory)?,
        })
    }

    pub(super) fn run(&self, args: &[&str]) -> Result<()> {
        let mut command = crate::platform::command("cargo", args)?;
        command
            .env("CARGO_TARGET_DIR", &self.target_directory)
            .env("CARGO_BUILD_TARGET_DIR", &self.target_directory)
            .env("CARGO_BUILD_BUILD_DIR", &self.build_directory);
        let step = match args.first() {
            Some(&"test") => "cargo test",
            Some(&"build") => "cargo build",
            _ => "cargo run --check-openapi",
        };
        app_cli::run_checked(command, step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_projects_with_the_same_binary_cannot_share_a_build_or_target() {
        let root = tempfile::tempdir().unwrap();
        let paths = |project: &str, target: &str, build: &str| {
            let project = root.path().join(project);
            ProjectCargo {
                target_directory: root.path().join(target),
                build_directory: root.path().join(build),
            }
            .scoped(
                &project,
                &crate::contract::hash(project.as_os_str().as_encoded_bytes()),
            )
            .unwrap()
        };
        let a = paths("한글 one", "shared", "objects");
        let b = paths("two", "shared", "objects");
        assert_ne!(a.target_directory, b.target_directory);
        assert_ne!(a.build_directory, b.build_directory);
        assert!(
            a.target_directory
                .starts_with(root.path().join("shared/miy"))
        );
        assert!(
            a.build_directory
                .starts_with(root.path().join("objects/miy"))
        );
        let again = paths("한글 one", "shared", "shared");
        assert_eq!(a.target_directory, again.target_directory);
        assert_eq!(again.build_directory, again.target_directory);
        let local = paths("one", "one/target", "one/target");
        assert_eq!(local.target_directory, root.path().join("one/target"));
        assert_eq!(local.build_directory, local.target_directory);
    }
}
