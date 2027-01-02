import AppKit

final class LibraryPanel: Pane {
    let choose = Tool("folder.badge.plus", "Open photos or a folder", title: "Open…")
    let recent = Tool("clock.arrow.circlepath", "Recent folders")
    let close = Tool("sidebar.left", "Hide Library")
    let settings = Tool("gearshape", "Settings", title: "Settings")
    private let title = label("Library", 14, weight: .semibold)
    private let sources = Pane()
    private let scroll: Scroll
    private let library: Library
    private var previous: [URL] = []
    private var count: Int?
    private var rows: [(button: Tool, folder: URL?)] = []

    init(_ library: Library) {
        self.library = library
        scroll = Scroll(sources)
        super.init()
        add(title, choose, close, settings, scroll, recent)
        choose.alignment = .left
        settings.alignment = .left
        recent.run = { [weak self] in
            guard let self else { return }
            let menu = NSMenu()
            let urls = NSDocumentController.shared.recentDocumentURLs
            if urls.isEmpty { menu.entry("No recent photos", enabled: false) {} }
            for url in urls {
                let item = menu.entry(url.lastPathComponent) { [weak self] in
                    self?.library.open([url], recursive: UserDefaults.standard.bool(forKey: "recursive"))
                }
                item.toolTip = url.path
            }
            menu.pop(under: recent)
        }
    }
    func update() {
        if previous != library.roots || count != library.all.count {
            previous = library.roots
            count = library.all.count
            for row in rows { row.button.removeFromSuperview() }
            rows.removeAll()
            let folders = Dictionary(grouping: library.all) { $0.url.deletingLastPathComponent() }
            addFolder(nil, n: library.all.count)
            for folder in folders.keys.sorted(by: {
                $0.path.localizedStandardCompare($1.path) == .orderedAscending
            }) {
                addFolder(folder, n: folders[folder]?.count ?? 0)
            }
            needsLayout = true
        }
        for row in rows { row.button.active = row.folder == library.filter.folder }
    }
    private func addFolder(_ url: URL?, n: Int) {
        let name = url?.lastPathComponent ?? "All photos"
        let b = Tool(url == nil ? "square.grid.2x2" : "folder", name, title: " \(name)  ·  \(n)", size: 14)
        b.toolTip = url?.path
        b.alignment = .left
        b.lineBreakMode = .byTruncatingMiddle
        b.run = { [weak self] in
            self?.library.filter.folder = url
            self?.library.refresh()
        }
        rows.append((b, url))
        sources.addSubview(b)
    }
    override func layout() {
        super.layout()
        let h = bounds.height
        let w = bounds.width
        title.place(20, 8, 124, 22)
        close.place(w - 44, 4, 28, 28)
        choose.place(20, 41, w - 74, 29)
        recent.place(w - 46, 41, 30, 29)
        scroll.place(0, 84, w, h - 126)
        sources.setFrameSize(NSSize(width: w, height: CGFloat(rows.count) * 34))
        for (i, row) in rows.enumerated() { row.button.place(17, CGFloat(i * 34), w - 34, 31) }
        settings.place(18, h - 34, w - 36, 30)
    }
}

final class Information: Pane {
    let close = Tool("xmark", "Close info", size: 12)
    let reveal = Tool("folder", "Show in Finder", title: "Show in Finder", size: 13)
    let checkpoint = Tool("rectangle.on.rectangle", "Inspection checkpoints", title: "Checkpoints", size: 13)
    private let title = label("Info", 14, weight: .semibold)
    private let name = label("", 15, weight: .semibold)
    private let details = NSTextField(wrappingLabelWithString: "")
    private let content = Pane()
    private let scroll: Scroll

    override init() {
        scroll = Scroll(content)
        super.init()
        details.isSelectable = true
        details.font = .systemFont(ofSize: 12.5)
        add(title, close, scroll)
        content.add(name, details, reveal, checkpoint)
        name.lineBreakMode = .byTruncatingMiddle
        checkpoint.alignment = .left
        reveal.alignment = .left
    }
    func update(_ session: EditingSession, photo: Photo?) {
        let m = session.photo?.id == photo?.id ? session.metadata : nil
        name.stringValue = photo?.name ?? "No photo selected"
        name.toolTip = photo?.path
        var fields = [(String, String)]()
        if let p = photo {
            fields.append(
                ("File", p.type + "   ·   " + ByteCountFormatter.string(fromByteCount: p.size, countStyle: .file))
            )
            if let width = m?.width, let height = m?.height {
                fields.append(("Dimensions", "\(width) × \(height)"))
            } else if session.photo?.id == p.id, session.developed {
                let size = session.stage.camera.photo
                fields.append(("Dimensions", "\(size.width) × \(size.height)"))
            }
            if let camera = m?.model { fields.append(("Camera", camera)) }
            if let lens = m?.lensModel { fields.append(("Lens", lens)) }
            var capture = [String]()
            if let focal = m?.focalLength { capture.append(String(format: "%.0f mm", focal)) }
            if let aperture = m?.aperture { capture.append(String(format: "ƒ/%.1f", aperture)) }
            if let time = m?.shutterSpeed, time > 0 {
                capture.append(time < 0.5 ? String(format: "1/%.0f s", 1 / time) : String(format: "%.2g s", time))
            }
            if let iso = m?.iso { capture.append("ISO \(iso)") }
            if !capture.isEmpty { fields.append(("Capture", capture.joined(separator: "  ·  "))) }
            if let taken = m?.dateTaken { fields.append(("Date taken", taken)) }
            fields.append(("Folder", p.url.deletingLastPathComponent().path))
            fields.append(("Edits", p.edited ? "Sidecar alongside the photo" : "Original"))
            fields.append(("Rating", p.rating == 0 ? "Unrated" : String(repeating: "★", count: min(p.rating, 5))))
        }
        let result = NSMutableAttributedString()
        for (i, field) in fields.enumerated() {
            result.append(
                NSAttributedString(
                    string: (i == 0 ? "" : "\n\n") + field.0 + "\n",
                    attributes: [
                        .font: NSFont.systemFont(ofSize: 11, weight: .semibold),
                        .foregroundColor: Theme.secondary,
                    ]))
            result.append(
                NSAttributedString(
                    string: field.1,
                    attributes: [
                        .font: NSFont.systemFont(ofSize: 13),
                        .foregroundColor: NSColor.labelColor,
                    ]))
        }
        details.attributedStringValue = result
        reveal.isEnabled = photo != nil
        checkpoint.isEnabled = session.canEdit && session.photo?.id == photo?.id
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let w = bounds.width - 40
        title.place(20, 8, w - 40, 22)
        close.place(w - 8, 4, 28, 28)
        scroll.place(0, 41, bounds.width, bounds.height - 41)
        name.place(20, 0, w, 24)
        details.preferredMaxLayoutWidth = w
        let height = ceil(details.fittingSize.height)
        details.place(20, 39, w, height)
        reveal.place(20, height + 52, w, 30)
        checkpoint.place(20, height + 87, w, 30)
        content.setFrameSize(NSSize(width: bounds.width, height: height + 128))
    }
}
