use anyhow::{Context, anyhow, ensure};
use nix::{
    sys::stat::{Mode, umask},
    unistd::{Gid, Group, User, chown, getuid},
};
use std::{
    env, fs, io,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    str::FromStr,
};
use tokio::net::UnixListener;
use tracing::{debug, info};

use crate::{
    config,
    system::{IS_FLATBOX, run_command},
};

pub fn get_socket_path() -> PathBuf {
    let uid = getuid();

    if let Ok(path) = env::var("LACT_DAEMON_SOCKET_PATH") {
        PathBuf::from_str(&path).unwrap()
    } else if uid.is_root() {
        PathBuf::from_str("/run/lactd.sock").unwrap()
    } else {
        PathBuf::from_str(&format!("/run/user/{uid}/lactd.sock")).unwrap()
    }
}

pub fn cleanup() {
    let socket_path = get_socket_path();

    if socket_path.exists() {
        fs::remove_file(socket_path).expect("failed to remove socket");
    }
    debug!("removed socket");
}

pub fn listen() -> anyhow::Result<(UnixListener, PathBuf)> {
    let socket_path = get_socket_path();

    if socket_path.exists() {
        match UnixStream::connect(&socket_path) {
            Err(err) if err.kind() == io::ErrorKind::ConnectionRefused => {
                info!("removing stale socket {}", socket_path.display());
                fs::remove_file(&socket_path).context("Could not remove stale socket")?;
            }
            _ => {
                return Err(anyhow!(
                    "Socket {} already exists. \
                    This probably means that another instance of lact-daemon is currently running. \
                    If you are sure that this is not the case, please remove the file",
                    socket_path.display()
                ));
            }
        }
    }

    let socket_mask = Mode::S_IXUSR | Mode::S_IXGRP | Mode::S_IRWXO;
    umask(socket_mask);

    let listener = UnixListener::bind(&socket_path)?;

    info!("listening on {socket_path:?}");
    Ok((listener, socket_path))
}

pub async fn set_permissions(
    socket_path: &Path,
    daemon_config: &config::Daemon,
) -> anyhow::Result<()> {
    if *IS_FLATBOX {
        for name in daemon_config
            .admin_user
            .iter()
            .chain(&daemon_config.admin_group)
        {
            ensure!(
                !name.is_empty() && name.trim_start().parse::<u32>().is_err(),
                "{name:?} is not a valid user or group name"
            );
        }

        // Let chown resolve the names on the host, the sandbox can only see local accounts
        let owner_arg = format!(
            "{}:{}",
            daemon_config.admin_user.as_deref().unwrap_or_default(),
            daemon_config
                .admin_group
                .clone()
                .unwrap_or_else(|| Gid::current().to_string())
        );

        let path = socket_path
            .to_str()
            .expect("Invalid socket path")
            .trim_start_matches("/run/host/root");

        run_command("chown", &["--", &owner_arg, path])
            .await
            .context("Could not set socket permissions")?;

        return Ok(());
    }

    let group = daemon_config
        .admin_group
        .as_ref()
        .map(|name| {
            Group::from_name(name)
                .context("Could not get group")?
                .with_context(|| format!("Group {name} does not exist"))
        })
        .transpose()?
        .map_or_else(Gid::current, |group| group.gid);

    let user = daemon_config
        .admin_user
        .as_ref()
        .map(|name| {
            User::from_name(name)
                .context("Could not get user")?
                .with_context(|| format!("User {name} does not exist"))
        })
        .transpose()?
        .map(|user| user.uid);

    debug!("using gid {group} uid {user:?} for socket");

    chown(socket_path, user, Some(group)).context("Could not set socket permissions")
}
