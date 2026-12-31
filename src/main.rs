#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod agent;
mod apps;
mod artifacts;
mod auth;
mod browser;
mod catalog;
mod changes;
mod code_mode;
mod codex;
mod context;
mod db;
mod graph;
mod harness;
mod hooks;
mod jobs;
mod lsp;
mod mcp;
mod memory;
mod openrouter;
mod providers;
mod sandbox;
mod server;
mod skills;
mod supabase;
mod usage;
mod web;
mod workspace;
#[allow(dead_code)]
mod gate {
    include!(concat!(env!("OUT_DIR"), "/gate.rs"));
}
use serde_json::{Value, json};
type Res<T> = Result<T, String>;
fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

fn main() {
    let runtime = tokio::runtime::Runtime::new().expect("Tokio");
    let args: Vec<String> = std::env::args().collect();
    let port = args
        .windows(2)
        .find(|a| a[0] == "--port")
        .and_then(|a| a[1].parse().ok())
        .unwrap_or(0);
    let home = std::env::var_os("CODEY_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            dirs::data_local_dir()
                .expect("Local data dir")
                .join("Codey")
        });
    let url = runtime
        .block_on(server::serve(home.clone(), port))
        .expect("Codey service");
    let smoke = args.iter().any(|v| v == "--smoke");
    let web = args.iter().any(|arg| arg == "--web") || !cfg!(windows);
    if smoke && web {
        let check = runtime.block_on(async {
            reqwest::Client::builder()
                .no_proxy()
                .timeout(std::time::Duration::from_secs(10))
                .build()?
                .get(&url)
                .send()
                .await?
                .error_for_status()?
                .text()
                .await
        });
        if !check.is_ok_and(|html| {
            html.contains("id=\"root\"")
                && html.contains("/assets/")
                && !html.contains("__CODEY_TOKEN__")
        }) {
            eprintln!("Codey smoke check failed");
            std::process::exit(2);
        }
        return;
    }
    if web {
        println!("{url}");
        runtime.block_on(async {
            let _ = tokio::signal::ctrl_c().await;
        });
        #[cfg(windows)]
        return;
    }
    #[cfg(windows)]
    {
        use tao::{
            dpi::LogicalSize,
            event::{Event, WindowEvent},
            event_loop::{ControlFlow, EventLoopBuilder},
            platform::windows::IconExtWindows,
            window::{Icon, Theme, WindowBuilder},
        };
        let events = EventLoopBuilder::<()>::with_user_event().build();

        let mut size = LogicalSize::new(1336.0_f64, 872.0_f64);
        if let Some(m) = events.primary_monitor() {
            let screen = m.size().to_logical::<f64>(m.scale_factor());
            size.width = size.width.min(screen.width * 0.93);
            size.height = size.height.min(screen.height * 0.86);
        }
        let window = WindowBuilder::new()
            .with_title("Codey")
            .with_window_icon(Icon::from_resource(32512, None).ok())
            .with_theme(Some(Theme::Dark))
            .with_visible(!smoke)
            .with_inner_size(size)
            .with_min_inner_size(LogicalSize::new(390., 520.))
            .build(&events)
            .unwrap();
        let mut ctx = wry::WebContext::new(Some(home.join("webview")));
        let prefix = format!("{url}/");
        let mut builder = wry::WebViewBuilder::new_with_web_context(&mut ctx)
            .with_url(&url)
            .with_background_color((16, 16, 18, 255))
            .with_navigation_handler(move |url| url.starts_with(&prefix))
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny);
        if smoke {
            let proxy = events.create_proxy();
            builder = builder
                .with_initialization_script(
                    r#"
                const ready = new MutationObserver(() => {
                  if (document.querySelector('#message') && document.querySelector('.today')) {
                    ready.disconnect();
                    window.ipc.postMessage('ready');
                  }
                });
                ready.observe(document,{subtree:true,childList:true});
            "#,
                )
                .with_ipc_handler(move |r| {
                    if r.body() == "ready" {
                        let _ = proxy.send_event(());
                    }
                });
        }
        let _view = builder.build(&window).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        events.run(move |event, _, control| {
            *control = if smoke {
                ControlFlow::WaitUntil(deadline)
            } else {
                ControlFlow::Wait
            };
            if smoke && std::time::Instant::now() >= deadline {
                *control = ControlFlow::ExitWithCode(2);
                return;
            }
            if let Event::UserEvent(()) = event {
                *control = ControlFlow::Exit;
            }
            if let Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } = event
            {
                *control = ControlFlow::Exit;
            }
        });
    }
}
