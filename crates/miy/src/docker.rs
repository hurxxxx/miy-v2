//! Docker process helpers shared by the local preview and Linux worker.
use crate::app_health as runtime_health;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::time::Duration;
use tokio::process::Command;
use uuid::Uuid;

pub(crate) async fn docker(args: &[&str]) -> Result<String> {
    let mut command = Command::new("docker");
    command
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let (child, _process_guard) =
        crate::owned_process::spawn(&mut command)
            .await
            .map_err(|_| {
                crate::runtime_contract::RuntimeFailure::new(
                    crate::runtime_contract::FailureCode::DockerUnavailable,
                )
            })?;
    let child = child.wait_with_output();
    let out = tokio::time::timeout(Duration::from_secs(90), child)
        .await
        .map_err(|_| {
            crate::runtime_contract::RuntimeFailure::new(
                crate::runtime_contract::FailureCode::DockerTimeout,
            )
        })?
        .map_err(|_| {
            crate::runtime_contract::RuntimeFailure::new(
                crate::runtime_contract::FailureCode::DockerUnavailable,
            )
        })?;
    anyhow::ensure!(out.status.success(), "docker_command_failed");
    Ok(String::from_utf8(out.stdout)?.trim().to_string())
}
pub(crate) async fn inspect(name: &str) -> Result<Value> {
    let value: Value = serde_json::from_str(&docker(&["inspect", name]).await?)?;
    Ok(value[0].clone())
}
// Each installation or preview needs a few endpoints. Docker 29 can choose
// a free subnet of the requested size without reserving an entire default pool.
// Keep Docker's automatic allocation on older clients and engines.
fn supports_auto_subnet(versions: &str) -> bool {
    let mut fields = versions.split_whitespace();
    let mut supported = || {
        fields
            .next()
            .and_then(|version| version.split_once('.'))
            .and_then(|(major, minor)| major.parse::<u32>().ok().map(|v| (v, minor)))
            .is_some_and(|(major, minor)| {
                major >= 29 && minor.starts_with(|c: char| c.is_ascii_digit())
            })
    };
    supported() && supported() && fields.next().is_none()
}

pub(crate) async fn create_bridge(name: &str, label: &str) -> Result<String> {
    let versions = docker(&[
        "version",
        "--format",
        "{{.Client.Version}} {{.Server.Version}}",
    ])
    .await?;
    let mut args = vec!["network", "create", "--driver", "bridge", "--label", label];
    if supports_auto_subnet(&versions) {
        args.extend(["--subnet", "0.0.0.0/28"]);
    }
    args.push(name);
    let id = docker(&args).await?;
    ensure!(valid_id(&id), "invalid_network_id");
    Ok(id)
}

pub(crate) fn valid_id(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

pub(crate) struct OwnedBridge {
    pub id: String,
    pub peers: Vec<String>,
}

fn parse_bridge(raw: &str, name: &str, label: &str, owner: &str) -> Result<OwnedBridge> {
    let bridges: Vec<Value> = serde_json::from_str(raw)?;
    let [bridge] = bridges.as_slice() else {
        anyhow::bail!("ambiguous_network_lookup")
    };
    ensure!(
        bridge["Name"] == name
            && bridge["Driver"] == "bridge"
            && bridge["Labels"][label] == owner
            && !owner.is_empty(),
        "unmanaged_network"
    );
    let id = bridge["Id"]
        .as_str()
        .filter(|id| valid_id(id))
        .context("invalid_network_id")?;
    let peers = bridge["Containers"]
        .as_object()
        .context("missing_network_peers")?;
    ensure!(
        peers.keys().all(|peer| valid_id(peer)),
        "invalid_network_peer"
    );
    Ok(OwnedBridge {
        id: id.to_owned(),
        peers: peers.keys().cloned().collect(),
    })
}

// A failed inspect cannot prove absence. Never remove a same-name replacement.
pub(crate) async fn owned_bridge(
    name: &str,
    label: &str,
    owner: &str,
) -> Result<Option<OwnedBridge>> {
    let ids = docker(&[
        "network",
        "ls",
        "--no-trunc",
        "--quiet",
        "--filter",
        &format!("name=^{name}$"),
    ])
    .await?;
    if ids.is_empty() {
        return Ok(None);
    }
    ensure!(valid_id(&ids), "ambiguous_network_lookup");
    let raw = docker(&["network", "inspect", &ids]).await?;
    let bridge = parse_bridge(&raw, name, label, owner)?;
    ensure!(bridge.id == ids, "network_lookup_mismatch");
    Ok(Some(bridge))
}

pub(crate) async fn healthy(port: i32, release: Uuid) -> Result<()> {
    let client = runtime_health::client()?;
    for _ in 0..40 {
        if runtime_health::probe(&client, port, release).await.is_ok() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    anyhow::bail!("app_health_failed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn explicit_auto_subnet_requires_a_capable_client_and_engine() {
        for pair in ["29.10.1-ce 29.0.0", "30.0 29.1.2"] {
            assert!(supports_auto_subnet(pair));
        }
        for pair in [
            "29.0.1 28.9.3",
            "28.0 29.0",
            "29.1",
            "29 29",
            "29.x 30.0",
            "a b",
            "29.0 29.0 28",
        ] {
            assert!(!supports_auto_subnet(pair));
        }
    }

    #[test]
    fn bridge_identity_and_peers_must_be_unambiguous() {
        let id = "a".repeat(64);
        let peer = "b".repeat(64);
        let base = json!({"Name":"test","Driver":"bridge","Labels":{"org.miy.preview":"test"},
            "Id":id,"Containers":{(peer.clone()):{}}});
        let parse =
            |value: Value| parse_bridge(&value.to_string(), "test", "org.miy.preview", "test");
        assert_eq!(parse(json!([base])).unwrap().peers, [peer]);
        assert!(parse(json!([base, base])).is_err());
        for (key, invalid) in [
            ("Name", json!("other")),
            ("Driver", json!("overlay")),
            ("Labels", json!({"org.miy.preview":"other"})),
            ("Id", json!("test")),
            ("Containers", json!(null)),
            ("Containers", json!({"short-id":{}})),
        ] {
            let mut altered = base.clone();
            altered[key] = invalid;
            assert!(parse(json!([altered])).is_err());
        }
    }
}
