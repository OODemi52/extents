import AppKit

/// A separate entry point links the same editor as the app. It owns the event
/// loop so a successful quit can be observed before the test exits.
@main @MainActor
final class WindowChecks: NSObject, NSApplicationDelegate {
    private var quitRequests = 0

    static func main() {
        let app = NSApplication.shared
        let runner = WindowChecks()
        app.setActivationPolicy(.prohibited)
        app.delegate = runner
        withExtendedLifetime(runner) { app.run() }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        // Also bound a hung bridge or a stalled main run loop.
        alarm(90)
        Task {
            do {
                try await checkWindow()
                exit(0)
            } catch {
                if CommandLine.arguments.last == "--diagnostics" {
                    print("FAIL synthetic diagnostics probe")
                } else {
                    print("FAIL \(error.localizedDescription)")
                }
                exit(1)
            }
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        quitRequests += 1
        return .terminateCancel
    }

    func require(_ ok: Bool, _ message: String) throws {
        if !ok { throw EditorError(message: message) }
    }

    func wait(for name: String, interval: Duration = .milliseconds(20), until ready: () -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(16)
        while ContinuousClock.now < deadline {
            if ready() { return }
            try await Task.sleep(for: interval)
        }
        throw EditorError(message: "Timed out waiting for \(name).")
    }

    func fixture(_ url: URL, seed: UInt8) throws -> Data {
        guard let image = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: 640, pixelsHigh: 420, bitsPerSample: 8,
            samplesPerPixel: 3, hasAlpha: false, isPlanar: false, colorSpaceName: .deviceRGB,
            bytesPerRow: 640 * 3, bitsPerPixel: 24), let bytes = image.bitmapData
        else { throw EditorError(message: "Unable to allocate the test pattern.") }
        for i in 0..<(640 * 420) {
            bytes[3 * i] = UInt8(i % 251)
            bytes[3 * i + 1] = seed
            bytes[3 * i + 2] = UInt8((i / 640) % 251)
        }
        guard let data = image.representation(using: .png, properties: [:]) else {
            throw EditorError(message: "Unable to encode the test pattern.")
        }
        try data.write(to: url, options: .withoutOverwriting)
        return data
    }

    // Deliver a drag to the same slider while its origin moves in the window.
    // Changing the local coordinate system must contribute zero exposure.
    private func checkExposureDrag(_ slider: AdjustmentSlider, in window: NSWindow,
                                   session: EditingSession) throws {
        let frame = slider.frame
        defer { slider.frame = frame }
        let width = Double(slider.bounds.width) - 20
        try require(slider.doubleValue == 0 && width > 50 && slider.window === window,
                    "Expected a neutral, laid out Exposure slider.")
        let start = slider.convert(NSPoint(x: slider.bounds.midX, y: slider.bounds.midY), to: nil)
        func event(_ type: NSEvent.EventType, _ dx: CGFloat) throws -> NSEvent {
            guard let event = NSEvent.mouseEvent(
                with: type, location: NSPoint(x: start.x + dx, y: start.y), modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, eventNumber: 0, clickCount: 1, pressure: 1)
            else { throw EditorError(message: "Unable to create the slider drag event.") }
            return event
        }

        slider.mouseDown(with: try event(.leftMouseDown, 0))
        slider.frame = frame.offsetBy(dx: -13, dy: 0)
        slider.mouseDragged(with: try event(.leftMouseDragged, 0))
        try require(session.edits?.current.recipe.exposure_ev == 0, "Panel motion changed Exposure.")
        slider.mouseDragged(with: try event(.leftMouseDragged, 25))
        slider.mouseUp(with: try event(.leftMouseUp, 25))
        let expected = Adjustment.exposure.value(at: 0.5 + 25 / width)
        try require(session.edits?.current.recipe.exposure_ev == expected,
                    "The drag included panel motion in the edit.")
        print("PASS Exposure uses only the 25 pt pointer delta when the control moves")
    }

    private func checkWindow() async throws {
        let args = CommandLine.arguments
        let probe = args.count == 3 && args[2] == "--diagnostics"
        try require((args.count == 2 || probe) && args[1] == getenv("HOME").map { String(cString: $0) },
                    "Run with bash macos/check.sh --window in temporary storage.")
        let home = URL(fileURLWithPath: args[1], isDirectory: true).resolvingSymlinksInPath()
        try require(home.lastPathComponent.hasPrefix("extents-window."), "Expected a test home.")
        if probe {
            try await checkDiagnostics(home: home)
            return
        }
        let a = home.appendingPathComponent("Alpha.png")
        let b = home.appendingPathComponent("Beta.png")
        let originalA = try fixture(a, seed: 64)
        let originalB = try fixture(b, seed: 192)
        let sidecar = a.appendingPathExtension("exts")
        let editor = Application()
        let window = editor.makeEditorWindow()
        let w = editor.workspace
        let session = w.session
        window.ignoresMouseEvents = true
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        try require(!window.isMovableByWindowBackground && !session.stage.mouseDownCanMoveWindow
            && !w.stripGrip.mouseDownCanMoveWindow, "An interactive view permits window dragging.")
        await w.start()
        try require(w.engineReady, session.failure ?? "Unable to start the engine.")
        w.library.open([b], recursive: false)
        w.library.open([a, b], recursive: false)
        try await wait(for: "both images") { !w.library.opening && w.library.visible.count == 2 }
        w.setDetail(true)
        let first = w.library.visible[0]
        try require(first.name == a.lastPathComponent, "The library selected the wrong file.")
        try await wait(for: "the first image") { session.canEdit || session.failure != nil }
        try require(session.canEdit && session.photo?.id == first.id, session.failure ?? "The photo is not editable.")
        guard let slider = w.inspector.adjustments.rows[.exposure]?.slider,
              let end = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [.function], timestamp: 0,
                windowNumber: window.windowNumber, context: nil, characters: "\u{f72b}",
                charactersIgnoringModifiers: "\u{f72b}", isARepeat: false, keyCode: 119)
        else { throw EditorError(message: "Unable to construct the slider key event.") }
        try await wait(for: "the Exposure track") { w.panelSlot.frame.width == 300 }
        w.layoutSubtreeIfNeeded()
        try checkExposureDrag(slider, in: window, session: session)
        try require(window.makeFirstResponder(slider), "Exposure did not accept focus.")
        window.sendEvent(end)
        try require(w.library.index == 0 && session.edits?.current.recipe.exposure_ev == slider.maxValue,
                    "End skipped the slider or changed photos.")
        session.adjust(.exposure, 0.5, grouping: false)
        try require(await session.flush(), session.failure ?? "Save failed.")
        let saved = try Data(contentsOf: sidecar)
        print("PASS End on a focused slider edits the selected photo")

        let layer = session.stage.metal
        session.stage.setScale(1.5)
        for n in 0...12 {
            window.setContentSize(NSSize(width: 950 + 50 * abs(6 - n), height: 620 + 30 * abs(6 - n)))
            if n == 2 || n == 6 { w.toggle(.adjustments) }
            w.layoutSubtreeIfNeeded()
            let stage = session.stage.convert(session.stage.bounds, to: w)
            let info = w.footer.info.convert(w.footer.info.bounds, to: w)
            try require(info.midX == w.bounds.maxX - 32 && info.midY == w.bounds.maxY - 22,
                        "Info moved away from its footer inset.")
            try require(stage.maxX == w.panelSlot.frame.minX, "The inspector separated from the stage.")
            try await Task.sleep(for: .milliseconds(16))
        }
        try await wait(for: "the inspector") { w.panelSlot.frame.width == 300 }
        try require(session.stage.metal === layer && session.settled, "Resize changed the layer or recipe.")
        try require(try Data(contentsOf: sidecar) == saved, "Resize changed the sidecar.")
        print("PASS resize and panel reversal retain one layer and the saved edit")

        let token = session.token
        w.library.select(1)
        w.library.select(0)
        w.library.open([a, b], recursive: false)
        try await wait(for: "reopen") { !w.library.opening }
        w.setDetail(true)
        try await wait(for: "a fresh selection") { session.canEdit && session.token != token }
        try require(session.photo?.id == w.library.visible.first?.id && session.edits?.current.recipe.exposure_ev == 0.5,
                    "Reopen lost the saved exposure or selected the wrong photo.")

        w.library.annotate(rating: 4)
        try require(editor.applicationShouldTerminate(NSApp) == .terminateCancel && editor.closing,
                    "Quit did not wait for the pending rating.")
        try await wait(for: "quit after annotation") { quitRequests == 1 }
        let refreshed = try await Engine.open([a], recursive: false)
        try require(refreshed.first?.rating == 4 && !editor.closing, "The rating was lost on quit.")
        try require(editor.applicationShouldTerminate(NSApp) == .terminateNow, "Clean quit still blocked.")
        print("PASS rating committed and reloaded before the second quit")

        guard var external = try JSONSerialization.jsonObject(with: saved) as? [String: Any],
            var recipe = external["recipe"] as? [String: Any]
        else { throw EditorError(message: "The sidecar has no recipe.") }
        recipe["exposure_ev"] = -0.75
        external["recipe"] = recipe
        let outside = try JSONSerialization.data(withJSONObject: external, options: .sortedKeys)
        try outside.write(to: sidecar, options: .atomic)
        session.adjust(.exposure, 1, grouping: false)
        w.library.select(1)
        try await wait(for: "conflict") { session.failure != nil && !session.working }
        try require(session.edits?.dirty == true && w.library.current?.name == a.lastPathComponent, "A conflict lost the edit.")
        try require(try Data(contentsOf: sidecar) == outside, "The external change was overwritten.")
        try require(try Data(contentsOf: a) == originalA && Data(contentsOf: b) == originalB,
                    "An original was modified.")
        try require(!FileManager.default.fileExists(atPath: b.appendingPathExtension("exts").path),
                    "A late edit escaped to another photo.")
        print("PASS conflicting external save preserves both the disk version and the pending edit")
        let prior = session.token
        let draft = session.edits?.current
        editor.explainSaveFailure()
        guard let keep = window.attachedSheet else { throw EditorError(message: "Missing conflict sheet.") }
        window.endSheet(keep, returnCode: .alertFirstButtonReturn)
        try await wait(for: "Keep Editing") { window.attachedSheet == nil }
        try require(session.edits?.current == draft && session.edits?.dirty == true,
                    "Keep Editing discarded the local draft.")
        editor.explainSaveFailure()
        guard let reopen = window.attachedSheet else { throw EditorError(message: "Missing reopen option.") }
        window.endSheet(reopen, returnCode: .alertThirdButtonReturn)
        try await wait(for: "Discard and Reopen") { session.token != prior && session.canEdit }
        try require(session.edits?.current.recipe.exposure_ev == -0.75 && session.settled,
                    "Reopen kept the conflicted document.")
        try require(window.makeFirstResponder(w.header.search), "Search did not receive focus.")
        guard let fieldEditor = w.header.search.currentEditor() else {
            throw EditorError(message: "Search did not activate a field editor.")
        }
        w.header.search.stringValue = "Beta"
        w.header.didSearch("Beta")
        try await wait(for: "the second image") { session.canEdit && session.photo?.name == b.lastPathComponent }
        try require(w.header.search.currentEditor() === fieldEditor && w.library.visible.count == 1,
                    "Filtering moved keyboard focus out of search.")
        try require(try Data(contentsOf: sidecar) == outside, "Reopen overwrote the external version.")
        try require(session.edits?.current.recipe.exposure_ev == 0, "An edit followed the selection.")
        print("PASS Keep Editing preserves the draft and Discard and Reopen restores navigation")
        print("PASS search keeps focus while the matching photo changes")
        try await checkCheckpoint(editor, home: home)
        print("PASS AppKit window, editing and quit")
    }

    private func checkCheckpoint(_ editor: Application, home: URL) async throws {
        editor.checkpoints()
        guard let sheet = editor.inspection?.window, let views = sheet.contentView?.subviews,
              let capture = views.compactMap({ $0 as? Tool }).first(where: { $0.toolTip == "Capture current render" }),
              let done = views.compactMap({ $0 as? Tool }).first(where: { $0.toolTip == "Done" }),
              let owner = editor.workspace.session.token
        else { throw EditorError(message: "The checkpoint sheet did not open.") }
        try await wait(for: "the checkpoint list") { capture.isEnabled }
        let before = quitRequests
        capture.run?()
        try require(editor.applicationShouldTerminate(NSApp) == .terminateCancel && editor.closing,
                    "Quit interrupted a checkpoint write.")
        try require(!done.isEnabled, "Checkpoint sheet dismissed during a write.")
        try await wait(for: "the checkpoint commit") {
            !editor.closing && sheet.sheetParent == nil && quitRequests == before + 1
        }
        let rows = try await Engine.send(Command(op: .checkpoints, token: owner), [Checkpoint].self)
        guard rows.count == 1, let image = rows.first?.artifacts.first else {
            throw EditorError(message: "Expected a checkpoint and a stored image.")
        }
        let url = URL(fileURLWithPath: image.path).resolvingSymlinksInPath()
        guard url.path.hasPrefix(home.path + "/"),
            let source = CGImageSourceCreateWithURL(url as CFURL, nil),
            let decoded = CGImageSourceCreateImageAtIndex(
                source, 0, [kCGImageSourceShouldCacheImmediately: true] as CFDictionary)
        else { throw EditorError(message: "Missing checkpoint image in temporary storage.") }
        try require(decoded.width == image.width && decoded.height == image.height, "Checkpoint size mismatch.")
        print("PASS checkpoint and preview committed before the second quit")
    }
}
