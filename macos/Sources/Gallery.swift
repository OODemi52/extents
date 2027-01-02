import AppKit

/// Grid and filmstrip share selection and thumbnail ownership. Only tiles in
/// the viewport (and one row either side) have views or request thumbnails.
final class Gallery: Pane {
    let library: Library
    let horizontal: Bool
    let thumbs: Thumbnails
    private let content = Pane()
    private let scroll: Scroll
    private var tiles = [Int: Tile]()
    private var recycle = [Tile]()
    private var slot = NSSize.zero
    private var inset: CGFloat = 0
    private var size = NSSize.zero
    private var adjusting = false
    private(set) var columns = 1
    var open: () -> Void = {}
    var menuForPhoto: () -> NSMenu = { NSMenu() }
    var scale: CGFloat = 176 { didSet { needsLayout = true } }

    init(_ library: Library, _ thumbs: Thumbnails, horizontal: Bool = false) {
        self.library = library
        self.thumbs = thumbs
        self.horizontal = horizontal
        scroll = Scroll(content, horizontal: horizontal)
        super.init()
        clipsToBounds = true
        addSubview(scroll)
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(
            self, selector: #selector(scrolled),
            name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        setAccessibilityLabel(horizontal ? "Filmstrip" : "Grid")
    }

    override func layout() {
        super.layout()
        guard bounds.width > 0, bounds.height > 0 else { return }
        adjusting = true
        let n = library.visible.count
        scroll.frame = bounds
        let w = bounds.width
        let h = bounds.height
        if horizontal {
            columns = max(1, n)
            slot = NSSize(width: floor((h - 26) * 1.52) + 8, height: h)
            size = NSSize(width: slot.width - 8, height: h - 26)
            inset = 12
            content.place(0, 0, max(w, CGFloat(n) * slot.width + 2 * inset), h)
        } else {
            columns = max(1, Int((w - 10) / (scale + 10)))
            let side = floor((w - 12) / CGFloat(columns))
            slot = NSSize(width: side, height: round((side - 12) * 0.73) + 44)
            size = NSSize(width: side - 12, height: slot.height - 12)
            inset = floor((w - side * CGFloat(columns)) / 2) + 6
            let rows = (n + columns - 1) / columns
            content.place(0, 0, w, max(h, 12 + slot.height * CGFloat(rows)))
        }
        adjusting = false
        scrolled()
    }

    func reload() {
        needsLayout = true
        if !isHidden { layoutSubtreeIfNeeded() }
    }
    func revealSelection() {
        guard let i = library.index, !isHidden else { return }
        layoutSubtreeIfNeeded()
        content.scrollToVisible(rect(i).insetBy(dx: -4, dy: -4))
        scrolled()
    }

    private func rect(_ i: Int) -> CGRect {
        let x = inset + CGFloat(i % columns) * slot.width
        let y = horizontal ? 13 : 12 + CGFloat(i / columns) * slot.height
        return CGRect(origin: NSPoint(x: x, y: y), size: size)
    }
    @objc func scrolled() {
        guard !adjusting, !isHidden, slot.width > 0, slot.height > 0 else { return }
        let viewport = scroll.contentView.bounds
        let first = horizontal ? Int(viewport.minX / slot.width) : Int(viewport.minY / slot.height)
        let last = horizontal ? Int(viewport.maxX / slot.width) : Int(viewport.maxY / slot.height)
        let stride = horizontal ? 1 : columns
        let start = max(0, first - 1) * stride
        let end = min(library.visible.count, (last + 2) * stride)
        for i in Array(tiles.keys) where i < start || i >= end {
            if let tile = tiles.removeValue(forKey: i) {
                tile.removeFromSuperview()
                if recycle.count < 48 { recycle.append(tile) }
            }
        }
        guard start < end else { return }
        for i in start..<end {
            let tile: Tile
            if let existing = tiles[i] {
                tile = existing
            } else {
                tile = recycle.popLast() ?? Tile(horizontal)
                tiles[i] = tile
                content.addSubview(tile)
                tile.select = { [weak self] double, flags in
                    guard let self else { return }
                    self.library.select(i, extend: flags.contains(.shift), toggle: flags.contains(.command))
                    if double { self.open() }
                }
                tile.context = { [weak self] in
                    guard let self else { return NSMenu() }
                    if library.visible.indices.contains(i), !library.selected.contains(library.visible[i].id) {
                        library.select(i)
                    }
                    return menuForPhoto()
                }
            }
            tile.frame = rect(i)
            let record = library.visible[i]
            tile.update(
                record, image: thumbs.image(record), primary: library.primary == record.id,
                selected: library.selected.contains(record.id))
        }
    }
}

private final class Tile: Pane {
    var select: (Bool, NSEvent.ModifierFlags) -> Void = { _, _ in }
    var context: () -> NSMenu = { NSMenu() }
    private var photo: Photo?
    private var icon: NSImage?
    private var primary = false
    private var selected = false
    private let horizontal: Bool
    init(_ horizontal: Bool) {
        self.horizontal = horizontal
        super.init()
        plate(Theme.canvas, radius: 7)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }
    func update(_ photo: Photo, image: NSImage?, primary: Bool, selected: Bool) {
        guard photo != self.photo || image !== icon || primary != self.primary || selected != self.selected else {
            return
        }
        self.photo = photo
        self.primary = primary
        self.selected = selected
        icon = image
        let suffix = photo.rating > 0 ? " · \(photo.rating) stars" : ""
        let info = photo.name + suffix + (photo.edited ? " · Edited" : "")
        setAccessibilityLabel(info)
        setAccessibilitySelected(selected)
        toolTip = info
        layer?.borderColor = primary ? NSColor.white.cgColor : Theme.accent.cgColor
        layer?.borderWidth = primary ? 2 : selected ? 1.5 : 0
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let photo else { return }
        let area = NSRect(x: 0, y: 0, width: bounds.width, height: bounds.height - (horizontal ? 0 : 28))
        if let icon, icon.size.width > 0, icon.size.height > 0 {
            let ratio = min(area.width / icon.size.width, area.height / icon.size.height)
            let w = icon.size.width * ratio
            let h = icon.size.height * ratio
            let dest = NSRect(x: area.midX - w / 2, y: area.midY - h / 2, width: w, height: h)
            icon.draw(
                in: dest, from: .zero, operation: .sourceOver, fraction: photo.flag == "rejected" ? 0.4 : 1,
                respectFlipped: true, hints: nil)
        } else {
            let ext = photo.type as NSString
            let style: [NSAttributedString.Key: Any] = [
                .font: NSFont.systemFont(ofSize: 11, weight: .medium),
                .foregroundColor: NSColor.secondaryLabelColor,
            ]
            ext.draw(
                at: NSPoint(x: area.midX - ext.size(withAttributes: style).width / 2, y: area.midY - 7),
                withAttributes: style)
        }
        let rating = String(repeating: "★", count: min(5, max(0, photo.rating)))
        let mark = (photo.flag == "picked" ? "⚑ " : photo.flag == "rejected" ? "× " : "") + rating
        if !mark.isEmpty {
            let attrs: [NSAttributedString.Key: Any] = [
                .font: NSFont.systemFont(ofSize: 10, weight: .semibold),
                .foregroundColor: NSColor.white,
            ]
            NSColor.black.withAlphaComponent(0.62).setFill()
            NSBezierPath(
                roundedRect: CGRect(
                    x: 5, y: area.maxY - 22, width: (mark as NSString).size(withAttributes: attrs).width + 10,
                    height: 17), xRadius: 4, yRadius: 4
            ).fill()
            (mark as NSString).draw(at: NSPoint(x: 10, y: area.maxY - 20), withAttributes: attrs)
        }
        if photo.edited {
            NSColor.white.setFill()
            NSBezierPath(ovalIn: NSRect(x: area.maxX - 14, y: 8, width: 6, height: 6)).fill()
        }
        if !horizontal {
            let paragraph = NSMutableParagraphStyle()
            paragraph.lineBreakMode = .byTruncatingMiddle
            paragraph.alignment = .center
            (photo.name as NSString).draw(
                in: CGRect(x: 7, y: area.maxY + 6, width: bounds.width - 14, height: 18),
                withAttributes: [
                    .paragraphStyle: paragraph, .font: NSFont.systemFont(ofSize: 11.5),
                    .foregroundColor: primary ? NSColor.white : Theme.secondary,
                ])
        }
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {
        window?.makeFirstResponder(nil)
        select(e.clickCount > 1, e.modifierFlags)
    }
    override func accessibilityPerformPress() -> Bool {
        select(true, [])
        return true
    }
    override func menu(for event: NSEvent) -> NSMenu? { context() }
}
