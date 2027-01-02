# Extents principles

These are proposed review practices. Check each pull request’s CI results to see what ran automatically.

## Protect the photograph and the edit

Leave originals untouched. Save a versioned recipe beside each photo. Verify the source and saved revision before writing. A late white balance pick must preserve newer exposure edits. Ignore it if the photographer changed white balance or switched photos.

If saving fails, explain the problem, retain a recoverable draft and offer Retry. Ask before discarding edits. Use disposable files to check switching photos, quitting and reopening. Test abrupt interruption separately.

## Share editing behavior across hosts

Keep decoding, processing, recipe validation and persistence in portable Rust. Isolate windows, input, accessibility, file permissions and presentation in host adapters. Keep the engine and CLI usable without a desktop window.

Use the same validated, undoable operations for manual edits and future agent edits. Require explicit permission for the photos an agent may access and the actions it may take. Permission to preview does not authorize saving or sharing. Let the photographer preview, reject, interrupt and undo changes.

## Keep interactions accessible and responsive

Give controls meaningful VoiceOver labels, values and actions. Support keyboard navigation, visible focus, sufficient contrast and reduced motion. Restore focus when a panel closes. In search, arrow keys should move the caret without changing photos.

Prioritize visible photos, limit background work and drop stale results. Check dragging, zooming and rapid selection under load. Measure the wait for a preview separately from the wait to start editing.

## Record decisions and review impact

The product owner approves design and behavior. The project manager records the scope and delegates implementation to one writer per checkout. Seek independent review for specific risks.

Explain safety assumptions beside the code that relies on them, especially ownership and lifetimes at language boundaries. Record lasting decisions, rationale and acceptance examples in the feature spec.

Follow the approved design. As the component catalog grows, use real controls and label each example **Existing**, **Exploring**, **Approved** or **Deprecated**.

## Pull request review

- What changes for the photographer? Which layers and failure modes are affected?
- Which tests or hands-on checks cover those risks? What remains unverified?
- Which spec and catalog entries changed? If unchanged, why?
- If performance could change, how do latency and memory compare with a pinned baseline on the same hardware and photos?
