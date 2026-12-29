//! One AppKit background beneath the Metal surface and transparent webview.
use anyhow::{Context, Result};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial,
    NSVisualEffectView, NSWindowOrderingMode,
};
use tauri::{WebviewWindow, Wry};

pub(super) fn install(window: &WebviewWindow<Wry>) -> Result<()> {
    let main = MainThreadMarker::new().context("window setup must run on the main thread")?;
    let view = window.ns_view()?.cast::<NSView>();
    // SAFETY: Tauri provides the live window's AppKit content view. We borrow
    // it only on the main thread during setup, never across a dispatch or await.
    let content = unsafe { view.as_ref() }.context("missing AppKit content view")?;
    let effect =
        NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(main), content.bounds());
    effect.setMaterial(NSVisualEffectMaterial::HUDWindow);
    effect.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    effect.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );

    // AppKit orders sibling views, but wgpu adds a sublayer directly to the
    // content view. Merely placing the effect below WebKit covers the photo.
    effect.setWantsLayer(true);
    let layer = effect.layer().context("missing material layer")?;
    layer.setZPosition(-1.0);
    content.addSubview_positioned_relativeTo(&effect, NSWindowOrderingMode::Below, None);
    Ok(())
}
