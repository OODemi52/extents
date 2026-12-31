import AppKit

final class EditorWindow: NSWindow {
    var command: ((NSEvent) -> Bool)?
    override func sendEvent(_ event: NSEvent) {
        // Focused controls own their keys, including Home, End, Space and Tab.
        if event.type == .keyDown, attachedSheet == nil,
            !(firstResponder is NSText), !(firstResponder is NSControl),
            command?(event) == true
        {
            return
        }
        super.sendEvent(event)
    }
}

@MainActor
final class Application: NSObject, NSApplicationDelegate, NSWindowDelegate {
    let workspace = Workspace()
    private var window: NSWindow!
    private(set) var closing = false
    private var pending = [URL]()
    var inspection: CheckpointWindow?
    var preferences: NSWindow?

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.appearance = NSAppearance(named: .darkAqua)
        let window = makeEditorWindow()
        window.setFrameAutosaveName("Extents AppKit")
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
        Task {
            await workspace.start()
            if !pending.isEmpty {
                workspace.load(pending)
                pending = []
            }
        }
    }

    func makeEditorWindow() -> NSWindow {
        let window = EditorWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1280, height: 800),
            styleMask: [.titled, .resizable, .closable, .miniaturizable, .fullSizeContentView],
            backing: .buffered, defer: false)
        self.window = window
        window.title = "Extents AppKit"
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.titlebarSeparatorStyle = .none
        window.isMovableByWindowBackground = false
        window.isReleasedWhenClosed = false
        window.isOpaque = false
        window.backgroundColor = .clear
        window.contentMinSize = NSSize(width: 900, height: 600)
        window.contentView = workspace
        window.initialFirstResponder = workspace
        window.delegate = self
        workspace.choose = { [weak self] in self?.choose() }
        installCommands()
        window.center()
        window.command = { [weak self] event in
            guard let self, !self.closing else { return false }
            return self.handleKey(event)
        }
        return window
    }

    func choose() {
        guard !closing else { return }
        let panel = NSOpenPanel()
        panel.title = "Open in Extents"
        panel.prompt = "Open"
        panel.message = "Choose photos or a folder. Saved edits create a .exts sidecar beside each photo."
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = true
        panel.canChooseFiles = true
        panel.resolvesAliases = true
        panel.beginSheetModal(for: window) { [weak self] reply in
            if reply == .OK { self?.workspace.load(panel.urls) }
        }
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        guard !closing else { return }
        if workspace.engineReady { workspace.load(urls) } else { pending.append(contentsOf: urls) }
    }
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        NSApp.terminate(nil)
        return false
    }
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard !closing else { return .terminateCancel }
        guard window?.makeFirstResponder(nil) != false else { return .terminateCancel }
        let session = workspace.session
        let writes = workspace.library.writes
        guard writes.pending || session.saving || session.edits?.dirty == true || session.edits?.pending == true
        else { return .terminateNow }

        // A nested termination loop can block a MainActor task when the close
        // originated on the main dispatch queue. Finish the save in the ordinary
        // event loop and recheck for newer edits on the second request.
        closing = true
        window.ignoresMouseEvents = true
        Task {
            // Applying a rating may change the filtered selection. Finish any
            // resulting document transition before checking the save again.
            let written = await writes.drain()
            let safe = await session.finish()
            closing = false
            window.ignoresMouseEvents = false
            if !safe {
                explainSaveFailure()
            } else if !written {
                let alert = NSAlert()
                alert.messageText = "A library change could not be saved"
                alert.informativeText = "Extents stayed open. Check your rating, flag or checkpoint and retry the change."
                _ = await alert.beginSheetModal(for: window.attachedSheet ?? window)
            } else {
                if let sheet = inspection?.window, sheet.sheetParent === window {
                    window.endSheet(sheet)
                }
                sender.terminate(nil)
            }
        }
        return .terminateCancel
    }
    func explainSaveFailure() {
        guard let reason = workspace.session.failure, window.attachedSheet == nil else { return }
        let alert = NSAlert()
        let state = workspace.session.edits
        let draft = state?.dirty == true || state?.pending == true ? state?.current : nil
        alert.messageText = draft == nil ? "Extents" : "Your changes have not been saved"
        alert.informativeText = reason
        alert.addButton(withTitle: draft == nil ? "OK" : "Keep Editing")
        if draft != nil {
            alert.informativeText += "\n\nDiscard and Reopen loses your unsaved adjustments and reads the edits on disk."
            alert.addButton(withTitle: "Retry Save")
            alert.addButton(withTitle: "Discard and Reopen").hasDestructiveAction = true
        }
        alert.beginSheetModal(for: window) { [weak self] action in
            guard let self, let draft, !closing, workspace.session.edits?.current == draft else { return }
            switch action {
            case .alertSecondButtonReturn:
                Task { await self.workspace.session.flush() }
            case .alertThirdButtonReturn:
                if !workspace.session.discardAndReopen(draft) {
                    workspace.note("An edit is still in progress. Try reopening again.")
                }
            default: break
            }
        }
    }

    func windowDidResignKey(_ notification: Notification) {
        workspace.session.stage.cancelPointer()
        for row in workspace.inspector.adjustments.rows.values { row.slider.endInteraction() }
    }
    func windowDidEndLiveResize(_ notification: Notification) {
        workspace.layoutSubtreeIfNeeded()
        workspace.session.stage.refreshGeometry()
    }
}
