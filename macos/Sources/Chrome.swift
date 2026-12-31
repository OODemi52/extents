import AppKit

final class Header: Pane, NSSearchFieldDelegate {
    let library = Tool("sidebar.left", "Library")
    let folder = Tool("folder", "Open a folder", title: " Library", size: 14)
    let search = NSSearchField()
    let filter = Tool("line.3.horizontal.decrease", "Filter")
    let edits = Tool("slider.horizontal.3", "Adjustments", size: 16)
    let picker = Tool("eyedropper", "Cancel sampler")
    let warning = Tool("exclamationmark.triangle", "Review unsaved changes")
    var didSearch: (String) -> Void = { _ in }
    private var delayedSearch: Task<Void, Never>?

    override init() {
        super.init()
        search.placeholderString = "Search photos"
        search.controlSize = .large
        search.sendsSearchStringImmediately = true
        search.delegate = self
        search.setAccessibilityLabel("Search photos")
        folder.lineBreakMode = .byTruncatingTail
        folder.alignment = .left
        warning.contentTintColor = Theme.warning
        warning.isHidden = true
        picker.isHidden = true
        add(library, folder, search, filter, picker, warning, edits)
    }
    // Only the unoccupied part of the header starts a window drag.
    override func mouseDown(with event: NSEvent) {
        guard let window, let container = superview,
            hitTest(container.convert(event.locationInWindow, from: nil)) === self
        else { return }
        window.performDrag(with: event)
    }

    func controlTextDidChange(_ obj: Notification) {
        delayedSearch?.cancel()
        delayedSearch = Task {
            do { try await Task.sleep(for: .milliseconds(85)) } catch { return }
            didSearch(search.stringValue)
        }
    }
    override func layout() {
        super.layout()
        let w = bounds.width
        let sw = min(380, max(180, w - 480))
        let x = floor((w - sw) / 2)
        library.place(88, 11, 32, 34)
        folder.place(125, 11, x - 138, 34)
        search.place(x, 10, sw, 36)
        filter.place(x + sw + 5, 10, 31, 36)
        warning.place(w - 121, 10, 33, 36)
        picker.place(w - 84, 10, 32, 36)
        edits.place(w - 49, 8, 40, 40)
    }
}

final class Footer: Pane {
    let grid = Tool("square.grid.2x2", "Grid")
    let detail = Tool("photo", "Detail")
    let sort = Tool("arrow.up.arrow.down", "Sort")
    let zoom = Tool("", "Zoom", title: "Fit")
    let status = label("", 11, weight: .regular, color: Theme.secondary, alignment: .center)
    let rating = Tool("star", "Ratings and flags", size: 13)
    let strip = Tool("film", "Filmstrip", size: 16)
    let info = Tool("info.circle", "Info", size: 16)
    let progress = NSProgressIndicator()
    override init() {
        super.init()
        status.lineBreakMode = .byTruncatingMiddle
        progress.style = .spinning
        progress.controlSize = .small
        progress.isDisplayedWhenStopped = false
        add(grid, detail, sort, zoom, status, rating, strip, info, progress)
    }
    override func layout() {
        super.layout()
        let w = bounds.width
        for (i, b) in [grid, detail, sort].enumerated() { b.place(24 + CGFloat(i) * 36, 6, 32, 32) }
        zoom.place(136, 6, 76, 32)
        status.place(232, 12, w - 464, 20)
        progress.place(211, 14, 16, 16)
        rating.place(w - 191, 6, 103, 32)
        strip.place(w - 85, 6, 32, 32)
        info.place(w - 48, 6, 32, 32)
    }
}

final class EmptyLibrary: Pane {
    let welcome = label("Open a photograph", 23, weight: .semibold, alignment: .center)
    let instructions = label(
        "Drop photos or a folder here to start editing.", 14, color: Theme.secondary, alignment: .center)
    let icon = NSImageView()
    let choose = Tool("folder", "Open photos", title: " Open Photos…", size: 15)
    override init() {
        super.init()
        plate(Theme.canvas, radius: 16)
        icon.image = symbol("photo.on.rectangle.angled", 43)
        icon.contentTintColor = Theme.secondary
        choose.prominent = true
        add(icon, welcome, instructions, choose)
    }
    override func layout() {
        super.layout()
        let w = bounds.width
        let x = floor(bounds.midX)
        let y = floor(bounds.midY)
        icon.place(x - 40, y - 100, 80, 62)
        welcome.place(6, y - 24, w - 12, 34)
        instructions.place(12, y + 16, w - 24, 21)
        choose.place(x - 77, y + 60, 154, 35)
    }
}
