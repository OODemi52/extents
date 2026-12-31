import AppKit

@MainActor final class CheckpointWindow: NSObject {
    let window: NSPanel
    private let session: EditingSession
    private let owner: UInt64
    private let writes: LibraryWrites
    private let done = Tool("", "Done", title: "Done")
    private let picture = NSImageView()
    private let selection = NSPopUpButton()
    private let name = NSTextField()
    private let capture = Tool("camera", "Capture current render", title: " Capture")
    private let remove = Tool("trash", "Delete selected checkpoint")
    private let restore = Tool("arrow.uturn.backward", "Apply checkpoint recipe", title: " Apply recipe")
    private let export = Tool("square.and.arrow.up", "Export PNG", title: " Export PNG")
    private let status = label("", 12, color: Theme.secondary)
    private var items = [Checkpoint]()
    private var preview: Task<Void, Never>?
    private var busy = false

    init(_ session: EditingSession, owner: UInt64, writes: LibraryWrites) {
        self.writes = writes
        self.owner = owner
        self.session = session
        window = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: 724, height: 555),
            styleMask: [.titled], backing: .buffered, defer: false)
        super.init()
        window.title = "Checkpoints · " + (session.photo?.name ?? "")
        window.isReleasedWhenClosed = false
        let body = Pane()
        window.contentView = body
        done.prominent = true
        done.run = { [weak self] in self?.dismiss() }
        picture.imageScaling = .scaleProportionallyUpOrDown
        picture.plate(Theme.canvas, radius: 12)
        name.placeholderString = "Checkpoint name"
        name.setAccessibilityLabel("Checkpoint name")
        selection.target = self
        selection.action = #selector(selected)
        body.add(selection, name, capture, remove, picture, status, export, restore, done)
        selection.place(16, 16, 258, 28)
        name.place(284, 17, 278, 24)
        capture.place(572, 14, 102, 30)
        remove.place(677, 14, 30, 30)
        picture.place(18, 58, 688, 424)
        status.place(18, 502, 296, 30)
        export.place(327, 502, 126, 30)
        restore.place(456, 502, 137, 30)
        done.place(610, 502, 94, 30)
        capture.run = { [weak self] in self?.captureCurrent() }
        remove.run = { [weak self] in self?.confirmRemove() }
        restore.run = { [weak self] in self?.applyRecipe() }
        export.run = { [weak self] in self?.exportPNG() }
    }
    func present(on host: NSWindow) {
        enable(false)
        host.beginSheet(window)
        Task { await reload() }
    }
    private func dismiss() {
        guard !busy else { return }
        window.sheetParent?.endSheet(window)
    }
    private var current: Checkpoint? {
        items.indices.contains(selection.indexOfSelectedItem) ? items[selection.indexOfSelectedItem] : nil
    }
    private func enable(_ enabled: Bool) {
        busy = !enabled
        done.isEnabled = enabled
        capture.isEnabled = enabled
        remove.isEnabled = enabled && current != nil
        export.isEnabled = enabled && current?.artifacts.first != nil
        restore.isEnabled = enabled && current != nil
        selection.isEnabled = enabled && !items.isEmpty
    }
    private func reload() async {
        enable(false)
        do {
            items = try await Engine.send(Command(op: .checkpoints, token: owner), [Checkpoint].self)
            selection.removeAllItems()
            if items.isEmpty { selection.addItem(withTitle: "No checkpoints yet") }
            for item in items { selection.addItem(withTitle: "\(item.id)   \(item.label)") }
            selected()
        } catch { status.stringValue = error.localizedDescription }
        enable(true)
    }
    private func file(_ item: Checkpoint) -> URL? {
        guard let path = item.artifacts.first?.path,
            let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
        else { return nil }
        let dir = base.appendingPathComponent("local.extents.review.appkit/inspection-checkpoints/artifacts")
            .resolvingSymlinksInPath()
        let file = URL(fileURLWithPath: path).resolvingSymlinksInPath()
        guard file.pathExtension.lowercased() == "png", file.path.hasPrefix(dir.path + "/") else { return nil }
        return file
    }
    @objc private func selected() {
        preview?.cancel()
        picture.image = nil
        status.stringValue = "Capture an edit to compare it later."
        guard let item = current, let url = file(item) else { return }
        status.stringValue = "Reading checkpoint…"
        preview = Task {
            let result = await Task.detached {
                guard let src = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil as CGImage? }
                return CGImageSourceCreateThumbnailAtIndex(
                    src, 0,
                    [
                        kCGImageSourceCreateThumbnailFromImageAlways: true,
                        kCGImageSourceThumbnailMaxPixelSize: 1600, kCGImageSourceShouldCacheImmediately: true,
                    ] as CFDictionary)
            }.value
            guard !Task.isCancelled else { return }
            if let result, let artifact = item.artifacts.first {
                picture.image = NSImage(cgImage: result, size: .zero)
                status.stringValue =
                    "\(artifact.width) × \(artifact.height)  ·  \(Adjustment.exposure.text(item.editRecipe.exposure_ev)) EV"
            } else {
                status.stringValue = "The stored image is unavailable."
            }
        }
    }
    private func write(_ perform: @escaping @MainActor () async throws -> Void) {
        guard !busy else { return }
        enable(false)
        writes.enqueue { [self] in
            defer { enable(true) }
            do {
                try await perform()
                return true
            } catch {
                status.stringValue = error.localizedDescription
                status.toolTip = status.stringValue
                return false
            }
        }
    }
    private func captureCurrent() {
        guard !busy, let record = session.edits?.current, record.token == owner else { return }
        let position = session.stage.camera.state
        let text = name.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        status.stringValue = "Capturing…"
        write { [self] in
            guard await session.flush(), session.edits?.current == record else {
                throw EditorError(message: "Finish saving before capture.")
            }
            _ = try await Engine.send(
                Command(
                    op: .checkpoint, token: owner, serial: record.serial,
                    label: text.isEmpty ? "Edit \(items.count+1)" : text, viewport: position), Artifact.self)
            name.stringValue = ""
            await reload()
        }
    }
    private func confirmRemove() {
        guard let item = current else { return }
        let alert = NSAlert()
        alert.messageText = "Delete “\(item.label)” and its stored preview?"
        alert.addButton(withTitle: "Cancel")
        alert.addButton(withTitle: "Delete")
        alert.beginSheetModal(for: window) { [weak self] response in
            guard response == .alertSecondButtonReturn, let self else { return }
            write {
                _ = try await Engine.send(
                    Command(op: .removeCheckpoint, token: self.owner, checkpoint: item.id), Bool.self)
                await self.reload()
            }
        }
    }
    private func applyRecipe() {
        guard owner == session.token, let item = current else { return }
        session.apply(item.editRecipe)
        dismiss()
    }
    private func exportPNG() {
        guard let item = current, let source = file(item) else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.png]
        panel.nameFieldStringValue = "Checkpoint \(item.id).png"
        panel.beginSheetModal(for: window) { [weak self] reply in
            guard reply == .OK, let dest = panel.url, let self else { return }
            // Never replace another image. FileManager's copy fails if dest exists.
            write {
                try await Task.detached { try FileManager.default.copyItem(at: source, to: dest) }.value
                self.status.stringValue = "Saved \(dest.lastPathComponent)"
            }
        }
    }
}

extension Application {
    func checkpoints() {
        let w = workspace
        guard let host = w.window, w.detail, w.session.canEdit, w.session.photo?.id == w.library.primary,
            let token = w.session.token, host.attachedSheet == nil
        else {
            w.note("Open a photo in Detail to inspect checkpoints.")
            return
        }
        host.makeFirstResponder(nil)
        inspection = CheckpointWindow(w.session, owner: token, writes: w.library.writes)
        inspection?.present(on: host)
    }
}
