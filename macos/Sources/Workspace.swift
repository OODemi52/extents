import AppKit

enum RightPane: Int { case hidden, adjustments, info }

struct Panels: Equatable {
    var library = false
    var context: RightPane = .adjustments
    var strip = true
}

private struct Extent: Equatable {
    // Match the unified shell's minimum columns when its panels are hidden.
    static let leftInset: CGFloat = 24
    static let rightInset: CGFloat = 56
    var left: CGFloat
    var right: CGFloat
    var bottom: CGFloat

    init(_ panels: Panels, detail: Bool, strip: CGFloat) {
        left = panels.library ? 280 : Self.leftInset
        right = panels.context == .hidden || (!detail && panels.context == .adjustments) ? Self.rightInset : 300
        bottom = panels.strip && detail ? strip : 0
    }
    func between(_ end: Self, _ progress: CGFloat) -> Self {
        var value = self
        value.left += (end.left - left) * progress
        value.right += (end.right - right) * progress
        value.bottom += (end.bottom - bottom) * progress
        return value
    }
}

final class FilmstripDivider: Pane {
    var change: (CGFloat) -> Void = { _ in }
    private var previous: CGFloat?
    override func resetCursorRects() { addCursorRect(bounds, cursor: .resizeUpDown) }
    override func mouseDown(with event: NSEvent) { previous = event.locationInWindow.y }
    override func mouseDragged(with event: NSEvent) {
        guard let previous else { return }
        change(event.locationInWindow.y - previous)
        self.previous = event.locationInWindow.y
    }
    override func mouseUp(with event: NSEvent) { previous = nil }
}

final class Workspace: Pane {
    override var acceptsFirstResponder: Bool { true }
    let session: EditingSession
    let library: Library
    let header = Header()
    let footer = Footer()
    let strip: Gallery
    let grid: Gallery
    let sidebar: LibraryPanel
    let inspector: Inspector
    let info = Information()
    let empty = EmptyLibrary()
    let thumbs: Thumbnails
    let stripGrip = FilmstripDivider()
    let material = NSVisualEffectView()
    let tint = Pane()
    let panelSlot = Pane()
    let librarySlot = Pane()
    private let frameView = Pane()
    private var previousPanels: Panels?
    private var position = Extent(Panels(), detail: true, strip: 112)
    private var transition: (from: Extent, to: Extent, start: Double)?
    private var clock: CADisplayLink?
    private(set) var panels = Panels()
    private(set) var detail = true
    private(set) var engineReady = false
    private(set) var stripHeight: CGFloat = 112
    private var statusNote = ""
    private var expiration: Task<Void, Never>?
    var choose: () -> Void = {}

    override init() {
        let library = Library()
        let thumbs = Thumbnails()
        let session = EditingSession(Stage())
        self.session = session
        self.library = library
        self.thumbs = thumbs
        inspector = Inspector(session)
        sidebar = LibraryPanel(library)
        strip = Gallery(library, thumbs, horizontal: true)
        grid = Gallery(library, thumbs)
        super.init()
        wantsLayer = true
        material.material = .hudWindow
        material.blendingMode = .behindWindow
        material.state = .active
        layer?.masksToBounds = true
        frameView.plate(Theme.canvas, radius: 16)
        panelSlot.clipsToBounds = true
        librarySlot.clipsToBounds = true
        panelSlot.add(inspector, info)
        librarySlot.add(sidebar)
        frameView.add(grid, session.stage, strip, stripGrip, empty)
        add(material, tint, frameView, librarySlot, panelSlot, header, footer)
        registerForDraggedTypes([.fileURL])
        applySettings()
        bind()
        update()
    }

    private func bind() {
        header.library.run = { [weak self] in self?.toggleLibrary() }
        header.folder.run = { [weak self] in self?.choose() }
        header.picker.run = { [weak self] in self?.cancelPicker() }
        header.edits.run = { [weak self] in self?.toggle(.adjustments) }
        header.didSearch = { [weak self] text in
            self?.library.filter.search = text
            self?.library.refresh()
        }
        empty.choose.run = { [weak self] in
            guard let self else { return }
            if library.filter.active { clearFilter() } else { choose() }
        }
        sidebar.choose.run = header.folder.run
        sidebar.close.run = header.library.run
        inspector.close.run = header.edits.run
        footer.grid.run = { [weak self] in self?.setDetail(false) }
        footer.detail.run = { [weak self] in self?.setDetail(true) }
        footer.info.run = { [weak self] in self?.toggle(.info) }
        footer.strip.run = { [weak self] in self?.toggleStrip() }
        info.close.run = footer.info.run
        grid.open = footer.detail.run ?? {}
        strip.open = footer.detail.run ?? {}
        stripGrip.change = { [weak self] dy in
            guard let self, detail, panels.strip else { return }
            let height = min(235, max(76, stripHeight + dy))
            guard height != stripHeight else { return }
            stripHeight = height
            // Dragging the divider changes geometry only. Leave the scope
            // request and the in-progress side panel animation alone.
            position.bottom = height
            if transition != nil {
                transition?.from.bottom = height
                transition?.to.bottom = height
            }
            needsLayout = true
        }
        session.changed = { [weak self] in self?.update() }
        session.recipeChanged = { [weak self] in self?.updateEditStatus() }
        session.onFailure = { [weak self] message in self?.note(message, seconds: 8) }
        session.saveBlocked = { [weak self] id in
            guard let self else { return }
            library.restore(id)
            header.search.stringValue = library.filter.search
        }
        session.saved = { [weak self] photo in self?.library.saved(photo) }
        session.rendered = { [weak self] in self?.refreshScope() }
        session.stage.changed = { [weak self] percent, picking in
            self?.footer.zoom.title = percent.map { String(format: "%.0f%%", $0) } ?? "Fit"
            self?.header.picker.isHidden = !picking
            self?.inspector.adjustments.picker.active = picking
        }
        thumbs.changed = { [weak self] _ in
            guard let self else { return }
            if detail { strip.scrolled() } else { grid.scrolled() }
        }
        library.willReplace = { [weak self] in
            guard let self else { return false }
            return await session.finish()
        }
        library.replacing = { [weak self] detail in
            guard let self, session.settled else { return false }
            session.endDocument()
            self.detail = detail
            header.search.stringValue = ""
            return true
        }
        library.onError = { [weak self] error in self?.note(error.localizedDescription, seconds: 8) }
        library.changed = { [weak self] in
            guard let self else { return }
            sidebar.update()
            grid.reload()
            strip.reload()
            update()
        }
        library.selectionChanged = { [weak self] in self?.selectCurrent() }
    }

    func applySettings() {
        let solid =
            UserDefaults.standard.bool(forKey: "solid")
            || NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency
        material.isHidden = solid
        tint.plate(solid ? Theme.solid : Theme.solid.withAlphaComponent(0.88))
    }

    func start() async {
        guard !engineReady else { return }
        layoutSubtreeIfNeeded()
        let size = session.stage.pixelSize
        do {
            try await Engine.start(layer: session.stage.metal, size: size)
            engineReady = true
            selectCurrent()
        } catch {
            session.notify(error)
            empty.instructions.stringValue = "The renderer could not start."
            empty.instructions.toolTip = error.localizedDescription
        }
    }

    func load(_ urls: [URL]) {
        guard !urls.isEmpty else { return }
        window?.makeFirstResponder(nil)
        let recursive = UserDefaults.standard.bool(forKey: "recursive")
        library.open(urls, recursive: recursive) { [weak self] in
            guard let self else { return }
            for url in urls.prefix(8).reversed() {
                NSDocumentController.shared.noteNewRecentDocumentURL(url)
            }
            setDetail(detail)
        }
    }
    func selectCurrent() {
        let current = library.current
        if detail, let current, engineReady {
            if current.id != session.photo?.id, header.search.currentEditor() == nil {
                window?.makeFirstResponder(nil)
            }
            session.select(current)
        }
        if detail { strip.revealSelection() } else { grid.revealSelection() }
        update()
    }
    func clearFilter() {
        header.search.stringValue = ""
        library.filter = LibraryFilter()
        library.refresh()
    }
    func cancelPicker() {
        session.stage.cancelPointer()
        header.picker.isHidden = true
        inspector.adjustments.picker.active = false
    }
    func setDetail(_ show: Bool) {
        window?.makeFirstResponder(nil)
        if !show { cancelPicker() }
        detail = show
        align(animated: false)
        update()
        layoutSubtreeIfNeeded()
        selectCurrent()
        if show { session.stage.present() }
    }
    func toggle(_ target: RightPane) {
        previousPanels = nil
        if target == .adjustments && !detail {
            setDetail(true)
            panels.context = .adjustments
        } else {
            panels.context = panels.context == target ? .hidden : target
        }
        if panels.context != .adjustments {
            window?.makeFirstResponder(nil)
            cancelPicker()
        }
        align()
    }
    func toggleLibrary() {
        previousPanels = nil
        panels.library.toggle()
        align()
    }
    func toggleStrip() {
        panels.strip.toggle()
        align()
    }
    func togglePanels() {
        window?.makeFirstResponder(nil)
        if let previousPanels {
            panels = previousPanels
            self.previousPanels = nil
        } else if panels.library || panels.context != .hidden {
            previousPanels = panels
            panels.context = .hidden
            panels.library = false
        } else {
            panels.library = true
            if detail { panels.context = .adjustments }
        }
        cancelPicker()
        align()
    }

    func refreshScope() {
        let show =
            detail && panels.context == .adjustments && session.canEdit && session.photo?.id == library.primary
        inspector.plot.refresh(show ? session.edits?.current : nil)
    }

    private func align(animated: Bool = true) {
        let end = Extent(panels, detail: detail, strip: stripHeight)
        if panels.context != .hidden {
            inspector.isHidden = panels.context != .adjustments
            info.isHidden = panels.context != .info
        }
        if animated && position != end && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
            && !UserDefaults.standard.bool(forKey: "reduceMotion")
        {
            transition = (position, end, CACurrentMediaTime())
            if clock == nil {
                let link = displayLink(target: self, selector: #selector(advance(_:)))
                link.add(to: .main, forMode: .common)
                clock = link
            }
        } else {
            settle(end)
        }
        update()
        refreshScope()
    }
    private func settle(_ end: Extent) {
        transition = nil
        position = end
        clock?.invalidate()
        clock = nil
        needsLayout = true
    }
    @objc private func advance(_ link: CADisplayLink) {
        guard let motion = transition else { return }
        let t = min(1, max(0, (link.targetTimestamp - motion.start) / 0.19))
        if t >= 1 { settle(motion.to) } else { position = motion.from.between(motion.to, 1 - pow(1 - t, 3)) }
        needsLayout = true
        layoutSubtreeIfNeeded()
    }

    override func layout() {
        super.layout()
        let w = bounds.width
        let h = bounds.height
        let x = position.left.rounded()
        let y: CGFloat = 56
        let width = w - x - position.right.rounded()
        let height = max(1, h - y - 44)
        let stripH = min(position.bottom.rounded(), height - 180)
        material.frame = bounds
        tint.frame = bounds
        header.place(0, 0, w, 56)
        footer.place(0, h - 44, w, 44)
        librarySlot.place(0, y, x, height)
        librarySlot.isHidden = x <= Extent.leftInset
        librarySlot.alphaValue = min(1, max(0, (x - Extent.leftInset) / 64))
        sidebar.place(0, 0, 280, height)
        panelSlot.place(x + width, y, w - x - width, height)
        panelSlot.isHidden = position.right.rounded() <= Extent.rightInset
        panelSlot.alphaValue = min(1, max(0, (position.right - Extent.rightInset) / 64))
        // A reveal clips an anchored inspector. Its controls never travel
        // independently of the window, even when the reveal reverses.
        for view in [inspector, info] { view.place(panelSlot.bounds.width - 300, 0, 300, height) }
        frameView.place(x, y, width, height)
        grid.place(0, 0, width, height)
        session.stage.place(0, 0, width, height - stripH)
        session.stage.refreshGeometry()
        empty.frame = frameView.bounds
        strip.isHidden = !detail || stripH < 1
        stripGrip.isHidden = strip.isHidden
        strip.place(0, height - stripH, width, stripHeight)
        stripGrip.place(0, height - stripH - 4, width, 8)
    }

    func note(_ text: String, seconds: Int = 4) {
        statusNote = text
        expiration?.cancel()
        expiration = Task {
            do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
            statusNote = ""
            update()
        }
        update()
    }

    func update() {
        let current = library.current
        let noPhotos = current == nil
        let unmatched = noPhotos && !library.all.isEmpty
        header.filter.active = library.filter.active
        header.library.active = panels.library
        header.edits.active = detail && panels.context == .adjustments
        header.folder.title =
            library.roots.count == 1 ? " " + (library.roots.first?.lastPathComponent ?? "Library") : " Library"
        footer.grid.active = !detail
        footer.detail.active = detail
        footer.info.active = panels.context == .info
        footer.strip.active = panels.strip && detail
        footer.strip.isEnabled = detail
        footer.zoom.isHidden = !detail
        footer.rating.isEnabled = !noPhotos
        footer.rating.title =
            current.map { $0.rating > 0 ? String(repeating: "★", count: min(5, $0.rating)) : "" } ?? ""
        footer.rating.image = symbol(
            current?.flag == "picked" ? "flag.fill" : current?.flag == "rejected" ? "xmark" : "star", 13)
        empty.isHidden = !noPhotos
        empty.welcome.stringValue = unmatched ? "No matching photos" : "Open a photograph"
        empty.instructions.stringValue =
            unmatched
            ? "Clear your filters to see your library." : "Drop photos or a folder here to start editing."
        empty.choose.title = unmatched ? " Clear Filters" : " Open Photos…"
        session.stage.isHidden = !detail || noPhotos || session.photo?.id != library.primary
        grid.isHidden = detail || noPhotos
        if detail { strip.scrolled() } else { grid.scrolled() }
        if !detail || noPhotos { inspector.plot.refresh(nil) }
        updateEditStatus()
        if window?.representedURL != current?.url { window?.representedURL = current?.url }
    }

    private func updateEditStatus() {
        let current = library.current
        let noPhotos = current == nil
        header.warning.isHidden = session.failure == nil
        header.warning.toolTip = session.failure
        inspector.update()
        if panels.context == .info { info.update(session, photo: current) }
        let n = library.visible.count
        let summary = "\(n) photo" + (n == 1 ? "" : "s")
        let selection = library.selected.count > 1 ? "\(library.selected.count) selected" : current?.name ?? ""
        let loading = !engineReady || (detail && !noPhotos && !session.developed && session.failure == nil)
        if library.opening || loading || session.saving {
            footer.progress.startAnimation(nil)
        } else {
            footer.progress.stopAnimation(nil)
        }
        let state = session.saving ? "Saving…" : session.edits?.dirty == true ? "Edited" : session.message
        let note = !statusNote.isEmpty ? statusNote : session.failure ?? ""
        footer.status.stringValue =
            !note.isEmpty
            ? note
            : library.opening
                ? "Reading library…"
                : !engineReady
                    ? "Starting Metal…"
                    : [summary, selection, detail ? state : ""].filter { !$0.isEmpty }.joined(
                        separator: "    ·    ")
        footer.status.toolTip = footer.status.stringValue
        let dirty = session.edits?.dirty == true
        if window?.isDocumentEdited != dirty { window?.isDocumentEdited = dirty }
    }
    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        sender.draggingPasteboard.canReadObject(
            forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) ? .copy : []
    }
    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        guard
            let urls = sender.draggingPasteboard.readObjects(
                forClasses: [NSURL.self],
                options: [.urlReadingFileURLsOnly: true]) as? [URL], !urls.isEmpty
        else { return false }
        load(urls)
        return true
    }
}
