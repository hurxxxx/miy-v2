//! Free-space floor on the Docker data root before work that adds images (V1-O1).
//!
//! On a single-host installation the platform database volume normally shares this
//! filesystem, so a server build or an image import must not consume its last free
//! space. The floor needs both enough bytes and enough percent free. An unknown
//! measurement refuses the work; setting both thresholds to 0 disables the check for
//! hosts whose Docker data root cannot be measured locally.
use crate::runtime_contract::{FailureCode, RuntimeFailure};
use anyhow::Result;

const GIB: u64 = 1 << 30;
pub(crate) const DEFAULT_MIN_FREE_GIB: u64 = 15;
pub(crate) const DEFAULT_MIN_FREE_PERCENT: u64 = 15;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Usage {
    pub(crate) total: u64,
    pub(crate) available: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Shortage {
    pub(crate) total: u64,
    pub(crate) available: u64,
    pub(crate) required: u64,
}

impl Shortage {
    pub(crate) fn summary(&self) -> String {
        format!(
            "Docker storage: {} bytes available, {} required, {} short.",
            self.available,
            self.required,
            self.required - self.available
        )
    }
}

impl std::fmt::Display for Shortage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(FailureCode::DockerStorageLow.as_str())
    }
}
impl std::error::Error for Shortage {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Floor {
    min_free_bytes: u64,
    min_free_percent: u64,
}

impl Floor {
    pub(crate) fn from_env() -> Result<Self> {
        Self::new(
            read(
                "MIY_DOCKER_MIN_FREE_GIB",
                DEFAULT_MIN_FREE_GIB,
                u64::MAX / GIB,
            )?,
            read("MIY_DOCKER_MIN_FREE_PERCENT", DEFAULT_MIN_FREE_PERCENT, 100)?,
        )
    }

    fn new(gib: u64, percent: u64) -> Result<Self> {
        anyhow::ensure!(percent <= 100, "invalid_docker_storage_floor");
        Ok(Self {
            min_free_bytes: gib.saturating_mul(GIB),
            min_free_percent: percent,
        })
    }

    fn disabled(self) -> bool {
        self.min_free_bytes == 0 && self.min_free_percent == 0
    }

    fn check_usage(self, usage: Usage) -> Result<()> {
        anyhow::ensure!(
            usage.total > 0 && usage.available <= usage.total,
            RuntimeFailure::new(FailureCode::DockerStorageUnknown)
        );
        let percent = (u128::from(usage.total) * u128::from(self.min_free_percent)).div_ceil(100);
        let required = self.min_free_bytes.max(percent as u64);
        anyhow::ensure!(
            usage.available >= required,
            Shortage {
                total: usage.total,
                available: usage.available,
                required
            }
        );
        Ok(())
    }
}

fn read(name: &str, default: u64, max: u64) -> Result<u64> {
    match std::env::var(name) {
        Err(std::env::VarError::NotPresent) => Ok(default),
        Ok(value) => match value.trim().parse::<u64>() {
            Ok(parsed) if parsed <= max => Ok(parsed),
            _ => anyhow::bail!("invalid_docker_storage_floor"),
        },
        Err(_) => anyhow::bail!("invalid_docker_storage_floor"),
    }
}

/// Parses `df --output=size,avail -B1 PATH`: a header line, then bytes total and available.
fn parse_df(output: &str) -> Option<Usage> {
    let mut lines = output.lines();
    let mut fields = lines.nth(1)?.split_whitespace();
    if lines.next().is_some() {
        return None;
    }
    let total = fields.next()?.parse().ok()?;
    let available = fields.next()?.parse().ok()?;
    fields
        .next()
        .is_none()
        .then_some(Usage { total, available })
}

#[cfg(not(target_os = "macos"))]
async fn measure(docker: impl AsyncFn(&[&str]) -> Result<String>) -> Result<Usage> {
    let root = docker(&["info", "--format", "{{.DockerRootDir}}"]).await?;
    let unknown = || RuntimeFailure::new(FailureCode::DockerStorageUnknown);
    if !root.starts_with('/') || root.contains('\n') {
        return Err(unknown().into());
    }
    let output = tokio::process::Command::new("df")
        .args(["--output=size,avail", "-B1", &root])
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|_| unknown())?;
    if !output.status.success() {
        return Err(unknown().into());
    }
    parse_df(&String::from_utf8_lossy(&output.stdout)).ok_or_else(|| unknown().into())
}

// Docker Desktop keeps its data root inside a Linux VM. The database volume
// in compose.yaml gives us a read-only measurement point there. A bind mount,
// external driver or local volume with driver options is not a suitable probe.
#[cfg(any(test, target_os = "macos"))]
async fn desktop_usage(
    docker: impl AsyncFn(&[&str]) -> Result<String>,
    database: &str,
) -> Result<Usage> {
    let info = docker(&[
        "info",
        "--format",
        "{{.OperatingSystem}}|{{.DockerRootDir}}",
    ])
    .await?;
    anyhow::ensure!(
        info == "Docker Desktop|/var/lib/docker",
        "unknown_desktop_root"
    );
    let mount = docker(&[
        "container", "inspect", "--format",
        r#"{{range .Mounts}}{{if and (eq .Destination "/var/lib/postgresql") (eq .Type "volume")}}{{.Name}}|{{.Source}}{{end}}{{end}}"#,
        "--", database,
    ]).await?;
    let valid_name = |s: &str| {
        s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    let Some((name, source)) = mount.split_once('|') else {
        anyhow::bail!("unknown_database_volume")
    };
    anyhow::ensure!(
        valid_name(name) && source == format!("/var/lib/docker/volumes/{name}/_data"),
        "unknown_database_volume"
    );
    let volume = docker(&[
        "volume",
        "inspect",
        "--format",
        "{{.Driver}}|{{if .Options}}custom{{else}}default{{end}}|{{.Mountpoint}}",
        "--",
        name,
    ])
    .await?;
    anyhow::ensure!(
        volume == format!("local|default|{source}"),
        "unknown_database_volume"
    );
    let df = docker(&[
        "exec",
        "--",
        database,
        "df",
        "--output=size,avail",
        "-B1",
        "/var/lib/postgresql",
    ])
    .await?;
    parse_df(&df).ok_or_else(|| anyhow::anyhow!("invalid_desktop_measurement"))
}

#[cfg(target_os = "macos")]
async fn measure(docker: impl AsyncFn(&[&str]) -> Result<String>) -> Result<Usage> {
    desktop_usage(docker, &crate::runtime::database_container()).await
}

// A sparse VM image can advertise more free space than its host volume.
// Refuse a shortage here without trying to reclaim unrelated BuildKit caches.
#[cfg(target_os = "macos")]
fn check_host_volume(floor: Floor, disk: &std::path::Path) -> Result<()> {
    let unknown = || RuntimeFailure::new(FailureCode::DockerStorageUnknown);
    anyhow::ensure!(disk.is_absolute() && disk.is_file(), unknown());
    let stats = rustix::fs::statvfs(disk).map_err(|_| unknown())?;
    let bytes = |blocks: u64| blocks.checked_mul(stats.f_frsize).ok_or_else(unknown);
    let usage = Usage {
        total: bytes(stats.f_blocks)?,
        available: bytes(stats.f_bavail)?,
    };
    floor.check_usage(usage).map_err(|err| {
        if err.is::<Shortage>() {
            RuntimeFailure::new(FailureCode::DockerStorageLow).into()
        } else {
            err
        }
    })
}

#[cfg(target_os = "macos")]
fn desktop_disk() -> Result<std::path::PathBuf> {
    if let Some(path) = std::env::var_os("MIY_DOCKER_DESKTOP_DISK") {
        return Ok(path.into());
    }
    let home = std::env::home_dir()
        .ok_or_else(|| RuntimeFailure::new(FailureCode::DockerStorageUnknown))?;
    Ok(home.join("Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw"))
}

/// Refuses work that adds images when the Docker data root is below the floor.
pub(crate) async fn preflight(docker: impl AsyncFn(&[&str]) -> Result<String>) -> Result<()> {
    let floor = Floor::from_env()?;
    if floor.disabled() {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    check_host_volume(floor, &desktop_disk()?)?;
    let usage = measure(docker)
        .await
        .map_err(|_| RuntimeFailure::new(FailureCode::DockerStorageUnknown))?;
    floor.check_usage(usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(total_gib: u64, available_gib: u64) -> Usage {
        Usage {
            total: total_gib * GIB,
            available: available_gib * GIB,
        }
    }

    #[test]
    fn floor_needs_both_bytes_and_percent() {
        let floor = Floor::new(15, 15).unwrap();
        assert!(floor.check_usage(usage(100, 15)).is_ok());
        assert!(
            floor.check_usage(usage(100, 14)).is_err(),
            "15% but below 15 GiB"
        );
        assert!(floor.check_usage(usage(937, 227)).is_ok());
        assert!(
            floor.check_usage(usage(937, 140)).is_err(),
            "15 GiB free but below 15%"
        );
        for usage in [
            Usage {
                total: 0,
                available: 0,
            },
            Usage {
                total: 1,
                available: 2,
            },
        ] {
            let error = floor.check_usage(usage).unwrap_err();
            assert_eq!(
                crate::runtime_contract::classify_failure(&error).code,
                FailureCode::DockerStorageUnknown
            );
        }
        let error = Floor::new(0, 15)
            .unwrap()
            .check_usage(Usage {
                total: 101,
                available: 15,
            })
            .unwrap_err();
        assert_eq!(error.downcast_ref::<Shortage>().unwrap().required, 16);
        assert!(!floor.disabled());
        assert!(Floor::new(0, 0).unwrap().disabled());
        assert!(Floor::new(0, 101).is_err());
    }

    #[test]
    fn df_output_is_parsed_strictly() {
        let sample = "     1B-blocks       Avail\n1006045179904 243745320960\n";
        assert_eq!(
            parse_df(sample),
            Some(Usage {
                total: 1_006_045_179_904,
                available: 243_745_320_960
            })
        );
        assert_eq!(parse_df("header only\n"), None);
        assert_eq!(parse_df("h\n12 x\n"), None);
        assert_eq!(parse_df("h\n12 3 4\n"), None);
        assert_eq!(parse_df("h\n12 3\n99 5\n"), None);
    }

    #[tokio::test]
    async fn desktop_only_measures_the_local_database_volume() {
        let source = "/var/lib/docker/volumes/lab_pgdata/_data";
        for (mount, driver, accepted) in [
            (format!("lab_pgdata|{source}"), "local|default", true),
            (format!("lab_pgdata|{source}"), "local|custom", false),
            (format!("lab_pgdata|{source}"), "other|default", false),
            ("lab_pgdata|/mnt/other".into(), "local|default", false),
            ("".into(), "local|default", false),
        ] {
            let usage = desktop_usage(
                async |args: &[&str]| {
                    Ok(match args[0] {
                        "info" => "Docker Desktop|/var/lib/docker".to_string(),
                        "container" => mount.clone(),
                        "volume" => format!("{driver}|{source}"),
                        "exec" if accepted => {
                            assert_eq!(args[2], "lab-postgres");
                            "size free\n100 91".into()
                        }
                        _ => panic!("unexpected storage probe"),
                    })
                },
                "lab-postgres",
            )
            .await;
            assert_eq!(
                usage.ok(),
                accepted.then_some(Usage {
                    total: 100,
                    available: 91
                })
            );
        }
    }

    #[tokio::test]
    #[ignore = "needs a local Docker daemon"]
    async fn the_real_docker_root_is_measured_and_a_full_floor_refuses() {
        #[cfg(target_os = "macos")]
        check_host_volume(Floor::new(0, 0).unwrap(), &desktop_disk().unwrap()).unwrap();
        let usage = measure(crate::docker::docker).await.unwrap();
        assert!(usage.total > 0 && usage.available < usage.total);
        let refused = Floor::new(0, 100).unwrap().check_usage(usage).unwrap_err();
        assert!(refused.is::<Shortage>());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn desktop_host_shortage_is_not_a_vm_cache_reclamation_request() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let disk = temp.path().join("Docker.raw");
        let floor = Floor::new(0, 100)?;
        for path in [temp.path(), &disk, "relative".as_ref()] {
            let failure = check_host_volume(floor, path).unwrap_err();
            assert_eq!(failure.to_string(), "docker_storage_unknown");
        }
        std::fs::write(&disk, [0u8])?;
        check_host_volume(Floor::new(0, 0)?, &disk)?;
        let failure = check_host_volume(floor, &disk).unwrap_err();
        assert_eq!(failure.to_string(), "docker_storage_low");
        assert!(!failure.is::<Shortage>());
        Ok(())
    }
}
