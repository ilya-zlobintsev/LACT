use lact_schema::args::GuiArgs;
use std::{path::Path, sync::Arc, time::Duration};
use waydriver::{CompositorRuntime, Session, SessionConfig};
use waydriver_capture_mutter::MutterCapture;
use waydriver_compositor_mutter::MutterCompositor;
use waydriver_input_mutter::MutterInput;

const TEST_DEVICES: &[&str] = &[
    "amd/rx9070xt",
    "amd/rx7900xtx",
    "amd/rx5700xt",
    "intel/b580",
];

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // This is a workaround for the gui being a library crate
    if std::env::var("_LACT_TEST_RUN_GUI").is_ok() {
        return lact_gui::run(GuiArgs::default());
    }

    for device in TEST_DEVICES {
        let sysfs_dir = Path::new("../tests/snapshots").join(device);
        let screenshot_dir = sysfs_dir.join("gui");
        std::fs::create_dir_all(&screenshot_dir)?;

        println!("Launching {device}");

        let mut compositor = MutterCompositor::new();
        compositor.start(Some("1280x800"), None).await?;

        let state = compositor.state().unwrap();
        let input = MutterInput::new(state.clone());
        let capture = MutterCapture::new(state);

        let exe_path = std::env::current_exe().unwrap();
        let exe_name = exe_path.file_name().unwrap().to_str().unwrap();
        let exe_path = exe_path.to_str().unwrap();

        let session = Arc::new(
            Session::start(
                Box::new(compositor),
                Box::new(input),
                Box::new(capture),
                SessionConfig {
                    command: exe_path.to_owned(),
                    args: vec![],
                    cwd: None,
                    app_name: exe_name.to_owned(),
                    video_output: None,
                    video_bitrate: None,
                    video_fps: None,
                    prewarm_visual: false,
                    visual_region_tuning: Default::default(),
                    visual_text_tuning: Default::default(),
                    visual_click_tuning: Default::default(),
                    gsettings_isolated: true,
                    xdg_isolated: true,
                    extra_env: [
                        ("_LACT_TEST_RUN_GUI", "1"),
                        ("_LACT_DRM_SYSFS_PATH", sysfs_dir.to_str().unwrap()),
                    ]
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .to_vec(),
                    capture_external_effects: false,
                },
            )
            .await?,
        );

        session
            .locate("//List[@name='navigation-sidebar']")
            .with_timeout(Duration::from_secs(30))
            .wait_for_visible()
            .await?;

        snapshot_ui(session.clone(), &screenshot_dir).await?;

        Arc::into_inner(session)
            .expect("session still has other Arc holders")
            .kill()
            .await?;
    }

    Ok(())
}

async fn snapshot_ui(session: Arc<Session>, screenshot_dir: &Path) -> anyhow::Result<()> {
    // println!("{}", session.ump_tree().await?);

    let page_buttons = session.locate("//List[@name='navigation-sidebar']/ListItem");

    for item in page_buttons.all().await? {
        item.click().await?;
        let page_name = item.name().await?.expect("should have a name");

        let path = screenshot_dir.join(format!("{page_name}.png"));
        std::fs::write(&path, session.take_screenshot().await?)?;

        println!("Captured {}", path.display());
    }

    Ok(())
}
