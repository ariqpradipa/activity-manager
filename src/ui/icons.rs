//! Embedded, tintable 24-unit symbols. No dependency on a platform symbol font.
use super::theme::Theme;
use crate::system::process::{ProcessInfo, ProcessKind};
use gpui::{AnyElement, Hsla, div, prelude::*, px, svg};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Clone, Copy)]
pub enum Icon {
    Mark,
    Processes,
    Pulse,
    Ports,
    Clock,
    Pause,
    Play,
    Auto,
    Sun,
    Moon,
    Panel,
    Cpu,
    Memory,
    Gpu,
    Disk,
    Network,
    Power,
    Overview,
    Search,
    List,
    Group,
    Tree,
    Close,
    Refresh,
    Up,
    Down,
    Right,
    Lock,
    Shield,
    Terminal,
    App,
    Alert,
    Settings,
    Minimize,
    Maximize,
    Restore,
}

pub fn icon(symbol: Icon, size: f32, color: Hsla) -> gpui::Svg {
    macro_rules! path {
        ($d:literal) => { concat!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d=""#, $d, r#""/></svg>"#) };
    }
    let data = match symbol {
        Icon::Mark => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="180 180 664 664"><path fill="none" stroke="black" stroke-width="78" stroke-linecap="round" d="M244 557l35-110M344 662l104-322M445 756l158-488M606 670l86-266M744 584l36-112"/></svg>"#
        }
        Icon::Processes => path!("M3 4h18v16H3zM3 9h18m-13 4h8m-8 3h5"),
        Icon::Pulse => path!("M2 12h5l3-9 4 18 3-9h5"),
        Icon::Ports => path!("M9 3h6v6H9zM3 16h6v5H3zm12 0h6v5h-6zM12 9v4m-6 3v-3h12v3"),
        Icon::Clock => path!("M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M12 7v5l3 2"),
        Icon::Pause => path!("M8 5v14m8-14v14"),
        Icon::Play => path!("M6 4l13 8-13 8Z"),
        Icon::Auto => path!("M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M12 3v18m3-17v16m3-14v12"),
        Icon::Sun => path!(
            "M17 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0M2 12h1m18 0h1M12 2v1m0 18v1M5 5l1 1m12 12 1 1M5 19l1-1M18 6l1-1"
        ),
        Icon::Moon => path!("M20.5 14A9 9 0 0 1 10 3.5 9 9 0 1 0 20.5 14Z"),
        Icon::Panel => path!("M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2ZM14 4v16"),
        Icon::Cpu => {
            path!("M5 5h14v14H5zM9 9h6v6H9zM9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3M19 9h3m-3 6h3")
        }
        Icon::Memory => path!("M2 6h20v10H2zM5 16v3m3-3v3m8-3v3m3-3v3M7 10v2m5-2v2m5-2v2"),
        Icon::Gpu => {
            path!("M2 4v16m0-14h19v11H2m4 0v2h6v-2m5-5.5a3 3 0 1 1-6 0 3 3 0 1 1 6 0M6 10v3")
        }
        Icon::Disk => path!("M2 14l4-10h12l4 10v4q0 2-2 2H4q-2 0-2-2zM2 14h20M6 17h.1m3 0h.1"),
        Icon::Network => path!("M7 3v17m-5-5 5 5 5-5M17 21V4m-5 5 5-5 5 5"),
        Icon::Power => path!("M2 6h17v12H2zM22 10v4M6 10v4m4-4v4m4-4v4"),
        Icon::Overview => path!("M4 4h6v6H4zm10 0h6v6h-6zM4 14h6v6H4zm10 0h6v6h-6z"),
        Icon::Search => path!("M17.5 10.5a7 7 0 1 1-14 0 7 7 0 1 1 14 0m-2 5 5 5"),
        Icon::List => path!("M4 6h.1M4 12h.1M4 18h.1M9 6h11M9 12h11M9 18h11"),
        Icon::Group => path!("M2 8l10-5 10 5-10 5zM2 12l10 5 10-5M2 16l10 5 10-5"),
        Icon::Tree => path!("M3 3h5v5H3zM5.5 8v10h8M6 11h7m1-2h6v4h-6zm0 7h6v4h-6z"),
        Icon::Close => path!("M6 6l12 12M6 18 18 6"),
        Icon::Refresh => path!("M20 10a8 8 0 1 0-1 7m1-13v6h-6"),
        Icon::Up => path!("M6 15l6-6 6 6"),
        Icon::Down => path!("M6 9l6 6 6-6"),
        Icon::Right => path!("M9 6l6 6-6 6"),
        Icon::Lock => path!("M5 10h14v11H5zM8 10V7a4 4 0 0 1 8 0v3m-4 5v1"),
        Icon::Shield => path!("M12 2l8 3v6q0 7-8 11-8-4-8-11V5zM9 12l2 2 4-4"),
        Icon::Terminal => path!("M4 5h16v14H4zm3 4 3 3-3 3m6 0h3"),
        Icon::App => path!("M4 4h16v16H4zM4 9h16M8 6.5h.1"),
        Icon::Alert => path!("M12 3l10 17H2zM12 10v3m0 3.5v.1"),
        Icon::Settings => path!("M12 2l9 5v10l-9 5-9-5V7zM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0"),
        Icon::Minimize => path!("M5 12h14"),
        Icon::Maximize => path!("M5 5h14v14H5z"),
        Icon::Restore => path!("M4 8h12v12H4zM8 8V4h12v12h-4"),
    };
    svg()
        .data(data.as_bytes())
        .size(px(size))
        .flex_shrink_0()
        .text_color(color)
}

pub fn process_icon(proc: &ProcessInfo, size: f32, theme: Theme) -> AnyElement {
    if proc.pid == std::process::id() {
        return div()
            .size(px(size))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .bg(gpui::rgb(0x1a2022))
            .child(icon(Icon::Mark, size * 0.82, gpui::rgb(0xb6f57a).into()))
            .into_any_element();
    }
    #[cfg(target_os = "macos")]
    if let Some(image) = proc.exe_path.as_deref().and_then(bundle_icon) {
        return gpui::img(image)
            .size(px(size))
            .flex_shrink_0()
            .into_any_element();
    }
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    if let Some(path) = proc.exe_path.clone() {
        return NativeIcon {
            path,
            kind: proc.kind,
            size,
            theme,
        }
        .into_any_element();
    }
    fallback(proc.kind, size, theme)
}

fn fallback(kind: ProcessKind, size: f32, theme: Theme) -> AnyElement {
    let (glyph, tint) = match kind {
        ProcessKind::System => (Icon::Settings, theme.text_secondary),
        ProcessKind::App => (Icon::App, theme.gpu),
        ProcessKind::Background => (Icon::Terminal, theme.text_secondary),
    };
    div()
        .size(px(size))
        .rounded_md()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(Theme::with_alpha(tint, 0.12))
        .child(icon(glyph, size * 0.76, tint))
        .into_any_element()
}

#[cfg(target_os = "macos")]
fn bundle_icon(exe: &str) -> Option<std::sync::Arc<gpui::Image>> {
    use objc2::AnyThread;
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
    use objc2_foundation::{NSDictionary, NSRect, NSSize, NSString};
    use std::{cell::RefCell, collections::HashMap, sync::Arc};

    // Helpers share the outer application icon. Ask AppKit once per visible bundle.
    let bundle = &exe[..exe.find(".app/")? + 4];
    type Cache = HashMap<String, Option<Arc<gpui::Image>>>;
    thread_local! { static ICONS: RefCell<Cache> = RefCell::new(HashMap::new()); }
    ICONS.with_borrow_mut(|cache| {
        if let Some(icon) = cache.get(bundle) {
            return icon.clone();
        }
        if cache.len() >= 256 {
            cache.clear();
        }
        let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(bundle));
        let mut rect = NSRect::new(Default::default(), NSSize::new(48., 48.));
        // SAFETY: the rectangle lives through the call and both option dictionaries are empty.
        let png = unsafe {
            let cg = image.CGImageForProposedRect_context_hints(&mut rect, None, None)?;
            NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg)
                .representationUsingType_properties(
                    NSBitmapImageFileType::PNG,
                    &NSDictionary::new(),
                )
        };
        let result = png.map(|data| {
            Arc::new(gpui::Image::from_bytes(
                gpui::ImageFormat::Png,
                data.to_vec(),
            ))
        });
        cache.insert(bundle.to_owned(), result.clone());
        result
    })
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[derive(gpui::IntoElement)]
struct NativeIcon {
    path: std::sync::Arc<str>,
    kind: ProcessKind,
    size: f32,
    theme: Theme,
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
impl RenderOnce for NativeIcon {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        if let Some(Some(image)) = window.use_asset::<Self>(&self.path, cx) {
            gpui::img(image)
                .size(px(self.size))
                .flex_shrink_0()
                .into_any_element()
        } else {
            fallback(self.kind, self.size, self.theme)
        }
    }
}

// GPUI deduplicates requests by executable, including unsuccessful lookups, and
// redraws the view when a background lookup completes.
#[cfg(any(target_os = "linux", target_os = "windows"))]
impl gpui::Asset for NativeIcon {
    type Source = std::sync::Arc<str>;
    type Output = Option<std::sync::Arc<gpui::RenderImage>>;
    #[cfg_attr(
        windows,
        allow(
            clippy::manual_async_fn,
            reason = "GPUI requires a static future independent of the borrowed App"
        )
    )]
    fn load(
        path: Self::Source,
        _cx: &mut gpui::App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        #[cfg(target_os = "linux")]
        let renderer = _cx.svg_renderer();
        async move {
            #[cfg(target_os = "linux")]
            {
                linux::load(&path)?.to_image_data(renderer).ok()
            }
            #[cfg(target_os = "windows")]
            {
                windows::load(&path).map(std::sync::Arc::new)
            }
        }
    }
}
