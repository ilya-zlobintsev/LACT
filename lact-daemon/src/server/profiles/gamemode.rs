use crate::system::IS_FLATBOX;
use anyhow::Context;
use lact_schema::ProfileProcessMap;
use libcopes::{PEvent, PID};
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeMap, ffi::OsString, fs, os::unix::fs::MetadataExt, path::PathBuf,
    process::Stdio,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    sync::mpsc,
    task::JoinHandle,
};
use tracing::{debug, error, info, warn};

pub const PROCESS_NAME: &str = "gamemoded";
const INTERFACE_NAME: &str = "com.feralinteractive.GameMode";
const DBUS_ADDRESS_ENV_PREFIX: &str = "DBUS_SESSION_BUS_ADDRESS=";

pub struct GameModeConnector {
    program_name: OsString,
    args_sets: BTreeMap<u32, Vec<OsString>>,
}

impl GameModeConnector {
    pub fn new(process_list: &ProfileProcessMap) -> Option<Self> {
        let flatbox = *IS_FLATBOX;
        let program_name = if flatbox { "nsenter" } else { "sudo" };

        let mut args_sets = BTreeMap::new();

        for (pid, info) in process_list {
            if info.name.as_ref() == PROCESS_NAME {
                let pid = PID::from(*pid);
                let process_path = PathBuf::from(pid);
                let metadata = process_path
                    .metadata()
                    .map_err(|err| error!("could not read gamemode process metadata: {err}"))
                    .ok()?;

                let gamemode_uid = metadata.uid();

                let dbus_addr_env = fs::read(process_path.join("environ"))
                    .map_err(|err| error!("could not read gamemode process env: {err}"))
                    .ok()
                    .and_then(|gamemode_env| {
                        gamemode_env
                            .split(|c| *c == b'\0')
                            .filter_map(|pair| std::str::from_utf8(pair).ok())
                            .find(|line| line.starts_with(DBUS_ADDRESS_ENV_PREFIX))
                            .context("Could not find DBUS env on gamemode process")
                            .map(str::to_owned)
                            .ok()
                    })
                    .unwrap_or_else(|| {
                        // Fallback value if actual address can't be read from env
                        format!("{DBUS_ADDRESS_ENV_PREFIX}unix:path=/run/user/{gamemode_uid}/bus")
                    });

                info!("connecting to gamemode with '{dbus_addr_env}'");

                // sudo-rs refuses to run with no_new_privs set by Flatbox.
                let mut base_args: Vec<OsString> = if flatbox {
                    vec![
                        "--target".into(),
                        "1".into(),
                        "--all".into(),
                        "--".into(),
                        "setpriv".into(),
                        format!("--reuid={gamemode_uid}").into(),
                        format!("--regid={}", metadata.gid()).into(),
                        "--clear-groups".into(),
                        "--".into(),
                        "env".into(),
                    ]
                } else {
                    vec!["-u".into(), format!("#{gamemode_uid}").into()]
                };
                base_args.extend_from_slice(&[
                    dbus_addr_env.into(),
                    "busctl".into(),
                    "--user".into(),
                    "--json".into(),
                    "short".into(),
                ]);
                args_sets.insert(gamemode_uid, base_args);
            }
        }

        if args_sets.is_empty() {
            info!("gamemode daemon not found");
            None
        } else {
            Some(Self {
                program_name: program_name.into(),
                args_sets,
            })
        }
    }

    pub async fn list_games(&self) -> anyhow::Result<Vec<i32>> {
        let mut pids = Vec::new();

        for base_args in self.args_sets.values() {
            let mut cmd = Command::new(&self.program_name);
            cmd.args(base_args)
                .arg("call")
                .arg(INTERFACE_NAME)
                .arg("/com/feralinteractive/GameMode")
                .arg(INTERFACE_NAME)
                .arg("ListGames")
                .kill_on_drop(true);
            debug!("running {cmd:?}");
            let output = cmd.output().await?;
            let response: GamesResponse =
                serde_json::from_slice(&output.stdout).with_context(|| {
                    format!(
                        "Could not parse busctl output: {}{}",
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr)
                    )
                })?;

            let instance_pids = response.data.into_iter().flatten().map(|(pid, _)| pid);
            pids.extend(instance_pids);
        }

        Ok(pids)
    }

    pub fn receieve_events(&self) -> anyhow::Result<GamemodeReceiverHandle> {
        let (tx, rx) = mpsc::channel(100);

        let mut handles = Vec::with_capacity(self.args_sets.len());
        let mut pid_groups = Vec::with_capacity(self.args_sets.len());

        for (uid, base_args) in &self.args_sets {
            let mut child = Command::new(&self.program_name)
                .args(base_args)
                .arg("monitor")
                .arg("--match")
                .arg(format!("sender={INTERFACE_NAME},type=signal"))
                .stdout(Stdio::piped())
                .process_group(0)
                .spawn()?;

            if let Some(pid) = child.id() {
                pid_groups.push(Pid::from_raw(pid.cast_signed()));
            }

            let stdout = child.stdout.take().context("No child stdout")?;
            let reader = BufReader::new(stdout);
            let mut lines = reader.lines();

            let tx = tx.clone();
            let uid = *uid;

            let handle = tokio::task::spawn_local(async move {
                debug!("gamemode watcher listening for user {uid}");
                loop {
                    match lines.next_line().await {
                        Ok(Some(line)) => match serde_json::from_str::<SignalMessage>(&line) {
                            Ok(msg) => match msg.member.as_str() {
                                "GameRegistered" => {
                                    if let Some(pid) = msg.extract_pid() {
                                        if tx.send(PEvent::Exec(pid.into())).await.is_err() {
                                            break;
                                        }
                                    } else {
                                        warn!("could not parse gamemode payload: {line}");
                                    }
                                }
                                "GameUnregistered" => {
                                    if let Some(pid) = msg.extract_pid() {
                                        if tx.send(PEvent::Exit(pid.into())).await.is_err() {
                                            break;
                                        }
                                    } else {
                                        warn!("could not parse gamemode payload: {line}");
                                    }
                                }
                                _ => (),
                            },
                            Err(err) => warn!("could not parse gamemode signal: {err}: {line}"),
                        },
                        Ok(None) => {
                            warn!("gamemode watcher process exited unexpectedly");
                            break;
                        }
                        Err(err) => {
                            error!("gamemode watcher error: {err}");
                            break;
                        }
                    }
                }
            });
            handles.push(handle);
        }

        Ok(GamemodeReceiverHandle {
            rx,
            handles,
            pid_groups,
        })
    }
}

pub struct GamemodeReceiverHandle {
    rx: mpsc::Receiver<PEvent>,
    handles: Vec<JoinHandle<()>>,
    pid_groups: Vec<Pid>,
}

impl GamemodeReceiverHandle {
    pub async fn recv(&mut self) -> Option<PEvent> {
        self.rx.recv().await
    }
}

impl Drop for GamemodeReceiverHandle {
    fn drop(&mut self) {
        for handle in self.handles.drain(..) {
            handle.abort();
        }

        for pid in &self.pid_groups {
            debug!("killing gamemode watcher task {pid}");

            match killpg(*pid, Signal::SIGKILL) {
                Ok(()) => {
                    info!("gamemode watcher {pid} exited");
                }
                Err(err) => {
                    error!("could not kill gamemode watcher child {pid}: {err}");
                }
            }
        }
    }
}

#[derive(Deserialize)]
struct GamesResponse {
    data: Vec<Vec<(i32, String)>>,
}

#[derive(Deserialize)]
struct SignalMessage {
    pub member: String,
    pub payload: SignalMessagePayload,
}

impl SignalMessage {
    fn extract_pid(&self) -> Option<i32> {
        self.payload
            .data
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(Value::as_i64)
            .and_then(|val| i32::try_from(val).ok())
    }
}

#[derive(Deserialize)]
struct SignalMessagePayload {
    data: Value,
}
