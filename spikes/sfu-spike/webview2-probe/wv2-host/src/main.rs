//! Throwaway WebView2 host: one tao window + wry WebView (WebView2 on Windows) per URL.
//!   wv2-host --data <user-data-dir> [--secs 45] [--permission log|allow] <url> [<url> ...]
//! Browser flags come from WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS, set by the caller before start.
//! Every PermissionRequested event WebView2 raises is printed (`PERMISSION ...`). With
//! `--permission log` the event is left at its default state (WebView2 would show its prompt);
//! with `--permission allow` the host answers Allow.

use std::time::Duration;

use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::WindowBuilder;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::PermissionRequestedEventHandler;
use windows::core::PWSTR;
use wry::{WebContext, WebViewBuilder, WebViewExtWindows};

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut data = std::env::temp_dir().join("wv2-host-data");
    let mut secs = 45u64;
    let mut allow = false;
    let mut urls = vec![];
    let mut it = argv.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--data" => data = it.next().unwrap().into(),
            "--secs" => secs = it.next().unwrap().parse().unwrap(),
            "--permission" => allow = it.next().unwrap() == "allow",
            _ => urls.push(a),
        }
    }
    println!(
        "HOST pid={} WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS={:?} data={}",
        std::process::id(),
        std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok(),
        data.display()
    );
    match wry::webview_version() {
        Ok(v) => println!("HOST WebView2 runtime version {v}"),
        Err(e) => println!("HOST webview_version error {e}"),
    }

    let event_loop = EventLoop::new();
    let mut ctx = WebContext::new(Some(data));
    let mut keep = vec![];
    for (i, url) in urls.iter().enumerate() {
        let window = WindowBuilder::new()
            .with_title(format!("wv2-host {url}"))
            .with_inner_size(LogicalSize::new(560.0, 520.0))
            .with_position(LogicalPosition::new(40.0 + 580.0 * i as f64, 40.0))
            .build(&event_loop)
            .unwrap();
        let webview = WebViewBuilder::new_with_web_context(&mut ctx)
            .with_url(url)
            .with_autoplay(true)
            .build(&window)
            .unwrap();
        unsafe {
            let core = webview.controller().CoreWebView2().unwrap();
            let label = url.clone();
            let handler = PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                    args.PermissionKind(&mut kind)?;
                    let mut uri = PWSTR::null();
                    args.Uri(&mut uri)?;
                    let uri = uri.to_string().unwrap_or_default();
                    println!("PERMISSION requested kind={} uri={uri} window={label} -> {}", kind.0, if allow { "ALLOW" } else { "default (prompt)" });
                    if allow {
                        args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?;
                    }
                }
                Ok(())
            }));
            let mut token = 0i64;
            core.add_PermissionRequested(&handler, &mut token).unwrap();
        }
        println!("HOST window {i} loading {url}");
        keep.push((window, webview));
    }

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(secs));
        println!("HOST exiting after {secs}s");
        std::process::exit(0);
    });

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _ = &keep;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            *control_flow = ControlFlow::Exit;
        }
    });
}
