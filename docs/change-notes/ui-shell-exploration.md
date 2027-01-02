# The unified editor

Grid, Detail and Inspector share one selection and one mounted renderer. This replaces the earlier comparison of multiple React shells. The entry point is [main.tsx](../../src/main.tsx). Use [the normal development command](../../README.md#run-locally) to inspect it.

The `scripts/compare-ui.mjs` helper expects the three historical design worktrees. Use the normal application for this review.

## What stays on screen

- Grid is opaque. Moving to Grid suspends the photo presentation and retains the decoded photo. Returning to the same photo in Detail preserves the manual framing. Changing the source resets it to Fit.
- Detail uses a webview above a native GPU surface. The frame has a rounded opening. The filmstrip sits on the picture without painting a second opaque bar. Its controls can still receive pointer and keyboard events. Inspector reuses the selected source.
- On macOS, the [background material](../../src-tauri/src/app/material.rs) sits below the Metal layer. A native effect installed above that layer can cover a correctly rendered photo. A successful decode or a histogram alone cannot tell whether the picture is visible.
- Frost and Solid are presentation preferences. Reduce Transparency takes precedence while enabled. It leaves the saved preference intact. A different OS compositor can give Frost a different appearance.

## The rectangle and the photo must agree

The [viewport hook](../../src/features/interaction-viewport/hooks/use-viewport-sync.ts) measures the active layout in physical pixels. A selection has a path and a request ID. Its viewport update carries both plus the current transform. A delayed reply from an earlier source cannot resume or finish a later one.

Resize events for the current source keep one in-flight request and the latest pending size. At dispatch the hook reads the **current** transform, so a Fit action can supersede manual zoom while a resize waits. Restoring a retained photo waits for the first post-layout size. This prevents Grid's transient panel widths from becoming a new zoom anchor.

The [native manager](../../src-tauri/src/renderer/presentation/manager.rs) owns suspension and resumption. The photo and the webview still have different presentation schedules. The solution reduces stale work and incorrect framing. It cannot promise synchronized frames during arbitrary compositor stalls.

## Browsing and focus

[Grid](../../src/features/gallery/grid/virtual-grid.tsx) and [the filmstrip](../../src/features/gallery/filmstrip/filmstrip.tsx) virtualize their items. If the selected option was visible before a resize, the gallery keeps it in view. After independent scrolling, the first visible row anchors the change. Interrupted animations account for scroll and column changes. The active option stays mounted for assistive technology even if the user scrolls away. Its position and set size refer to the filtered result.

Keyboard navigation follows the active photo collection. Text fields and editing controls retain their own keys. A folder rescan clears the retained source and old thumbnail and preview queries, even if a new file has the same name. A pending save finishes before the new scan can select a matching path. A failed save keeps its recovery UI.

Speculative requests occupy at most two workers and at most half the thumbnail pool. The queue retains up to 96 pending paths, favoring recent requests. Visible tiles request their own work. Jobs for the same cache file share a completion channel. Removing the only sender wakes waiters even if a job produced no file. A waiter can then retry in the foreground. This is a local bound on thumbnail prefetch. Coordinating every image, scope and cache job remains separate work.

## How to check a change

1. Open a folder whose final row is incomplete. Use End, resize and open each panel. The selected tile should remain visible. Scroll away and resize again. The list should follow the row you are looking at.
2. Toggle Grid and Detail three times at manual zoom. Check the image center and scale. Change to Fit while adjusting the window. Switch to Inspector and select a different photo before the resize completes.
3. Try the same bright and dark frames in Frost and Solid. Confirm that both show the actual picture. Toggle a panel and resize the filmstrip, then hide the panel and check that it no longer intercepts input.
4. Rescan a folder after replacing a disposable picture under its original name. Confirm that the new thumbnail, full image and controls agree. Check the prior file's saved edits separately.

`npm run test:ui` exercises the React application with simulated Tauri replies. A native window check is still needed for Metal layer order, real pointer delivery and compositor timing. See [the integrated results and limits](ui-performance-overhaul.md).
