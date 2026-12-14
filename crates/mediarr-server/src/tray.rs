//! The system tray icon (`--tray`, built with the cargo feature `tray`): an icon in the
//! desktop's tray with Open (the interface in the browser), the status, and Quit. Upstream's
//! tray applications, whose runtime mode is `tray`.
//!
//! The icon's event loop takes the main thread (macOS requires it there; Windows and the GTK
//! of Linux want the thread the icon was made on); the application runs on the async runtime's
//! threads and tells the loop when it listens and when it has ended. Quit stops the
//! application as a shutdown does, and the loop ends once it has.

use std::io::Write;
use std::process::ExitCode;

use mediarr_fs::Fs;
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::run_return::EventLoopExtRunReturn;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::{Cli, Exit, finish_logging, init_logging, media_modules, serve_reporting, stop_signal};

/// What the event loop is told.
enum Note {
    /// An item of the menu was chosen.
    Menu(MenuEvent),
    /// The application is started and listening.
    Listening { url: String, fs: Fs, safe_mode: bool },
    /// The application has ended: how, or why it could not run.
    Ended(Result<Exit, String>),
}

/// Runs the application with a tray icon until it is stopped, from the icon's Quit, by a
/// signal, or by a shutdown or restart from the interface.
pub fn run(runtime: &tokio::runtime::Runtime, cli: Cli) -> ExitCode {
    crate::set_tray_mode();
    let mut event_loop = EventLoopBuilder::<Note>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    {
        let proxy = proxy.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event| {
            let _ = proxy.send_event(Note::Menu(event));
        })));
    }
    let (quit, quit_asked) = tokio::sync::oneshot::channel::<()>();
    runtime.spawn(application(cli, quit_asked, proxy.clone()));

    let open = MenuItem::new("Open Mediarr", false, None);
    let status = MenuItem::new("Starting", false, None);
    let quit_item = MenuItem::new("Quit Mediarr", true, None);
    let menu = Menu::new();
    if let Err(error) = menu.append_items(&[&open, &status, &PredefinedMenuItem::separator(), &quit_item]) {
        tracing::warn!(%error, "the menu of the tray icon could not be made");
    }
    let mut menu = Some(menu);
    let mut icon: Option<TrayIcon> = None;
    let mut quit = Some(quit);
    let mut target: Option<(String, Fs, bool)> = None;
    let mut ended: Option<Result<Exit, String>> = None;
    let handle = runtime.handle().clone();

    event_loop.run_return(|event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                tracing::info!("the tray icon is shown once Mediarr has started");
            }
            Event::UserEvent(Note::Menu(event)) => {
                if event.id == *open.id() {
                    if let Some((url, fs, safe_mode)) = target.clone() {
                        handle.spawn(async move {
                            if let Err(error) = fs.open_in_browser(&url).await {
                                if safe_mode {
                                    tracing::info!(%url, "safe mode is on, so the browser is not started; open the address yourself");
                                } else {
                                    tracing::warn!(%error, %url, "the browser could not be opened");
                                }
                            }
                        });
                    }
                } else if event.id == *quit_item.id()
                    && let Some(quit) = quit.take()
                {
                    status.set_text("Stopping…");
                    open.set_enabled(false);
                    quit_item.set_enabled(false);
                    let _ = quit.send(());
                }
            }
            // The loop runs, as the icon needs, and the data directory is known: the picture
            // that Linux desktops read from a file is kept there, which safe mode allows.
            Event::UserEvent(Note::Listening { url, fs, safe_mode }) => {
                let said = if safe_mode { format!("Running at {url} (safe mode)") } else { format!("Running at {url}") };
                status.set_text(&said);
                open.set_enabled(true);
                let mut builder = TrayIconBuilder::new()
                    .with_tooltip(format!("Mediarr: {said}"))
                    .with_icon(picture())
                    .with_temp_dir_path(fs.app_data().join("tray"));
                if let Some(menu) = menu.take() {
                    builder = builder.with_menu(Box::new(menu));
                }
                match builder.build() {
                    Ok(made) => icon = Some(made),
                    Err(error) => tracing::warn!(
                        %error,
                        "the tray icon could not be shown; Mediarr runs on, and stops with Ctrl-C or from System in the interface"
                    ),
                }
                target = Some((url, fs, safe_mode));
            }
            Event::UserEvent(Note::Ended(how)) => {
                ended = Some(how);
                drop(icon.take());
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });

    match ended {
        Some(Ok(Exit::Stopped)) => ExitCode::SUCCESS,
        Some(Ok(Exit::Restart)) => {
            // Everything was closed in order; the program starts again in this one's place,
            // with the same arguments, so with its icon.
            let error = mediarr_fs::restart_current_process();
            let _ = writeln!(std::io::stderr(), "mediarr: could not start again: {error}");
            ExitCode::FAILURE
        }
        Some(Err(message)) => {
            let _ = writeln!(std::io::stderr(), "mediarr: {message}");
            ExitCode::FAILURE
        }
        // The desktop session went away under the loop; the application is stopped with it.
        None => {
            if let Some(quit) = quit.take() {
                let _ = quit.send(());
            }
            ExitCode::FAILURE
        }
    }
}

/// The application, on the runtime: logging, then serving until a signal or the icon's Quit.
async fn application(cli: Cli, quit: tokio::sync::oneshot::Receiver<()>, proxy: EventLoopProxy<Note>) {
    let ended = async {
        init_logging(&cli).await.map_err(|e| e.to_string())?;
        let stop = async move {
            tokio::select! {
                () = stop_signal() => {}
                _ = quit => {}
            }
        };
        let listening = {
            let proxy = proxy.clone();
            move |core: &mediarr_core::Core, url: &str| {
                let _ = proxy.send_event(Note::Listening {
                    url: url.to_string(),
                    fs: core.fs().clone(),
                    safe_mode: core.fs().safe_mode(),
                });
            }
        };
        match serve_reporting(&cli, media_modules(), stop, listening).await {
            Ok(exit) => Ok(exit),
            Err(e) => {
                tracing::error!(error = %e, "mediarr stopped with an error");
                finish_logging().await;
                Err(format!("mediarr stopped with an error: {e}"))
            }
        }
    }
    .await;
    let _ = proxy.send_event(Note::Ended(ended));
}

/// The icon: the interface's, a rounded dark square with a blue M, drawn at 64 pixels.
fn picture() -> Icon {
    const SIZE: u32 = 64;
    const SCALE: f32 = SIZE as f32 / 32.0;
    let background = [0x0b, 0x0d, 0x12];
    let stroke = [0x7c, 0x9c, 0xff];
    // The M of the favicon, in its 32-unit square.
    let path = [(7.0, 23.0), (7.0, 9.0), (16.0, 18.0), (25.0, 9.0), (25.0, 23.0)];
    let half_width = 1.6;
    let radius = 7.0;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (px, py) = ((x as f32 + 0.5) / SCALE, (y as f32 + 0.5) / SCALE);
            // Coverage of the rounded square, softened over one pixel.
            let (cx, cy) = (px.clamp(radius, 32.0 - radius), py.clamp(radius, 32.0 - radius));
            let outside = ((px - cx).hypot(py - cy) - radius) * SCALE;
            let square = (0.5 - outside).clamp(0.0, 1.0);
            let near = path
                .windows(2)
                .map(|segment| distance(px, py, segment[0], segment[1]))
                .fold(f32::INFINITY, f32::min);
            let line = (0.5 - (near - half_width) * SCALE).clamp(0.0, 1.0);
            let mix = |b: u8, s: u8| (f32::from(b) * (1.0 - line) + f32::from(s) * line).round() as u8;
            rgba.extend_from_slice(&[
                mix(background[0], stroke[0]),
                mix(background[1], stroke[1]),
                mix(background[2], stroke[2]),
                (square * 255.0).round() as u8,
            ]);
        }
    }
    // The size and the buffer agree by construction.
    Icon::from_rgba(rgba, SIZE, SIZE).unwrap_or_else(|_| unreachable!("a 64 by 64 RGBA picture is an icon"))
}

/// The distance from a point to a segment.
fn distance(px: f32, py: f32, (ax, ay): (f32, f32), (bx, by): (f32, f32)) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let along = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (px - (ax + along * dx)).hypot(py - (ay + along * dy))
}
