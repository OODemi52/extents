import AppKit

@MainActor
enum Theme {
    static let canvas = NSColor(srgbRed: 0.096, green: 0.096, blue: 0.106, alpha: 1)
    static let solid = NSColor(srgbRed: 0.155, green: 0.155, blue: 0.17, alpha: 1)
    static let rule = NSColor.white.withAlphaComponent(0.105)
    static let secondary = NSColor(calibratedWhite: 0.76, alpha: 1)
    static let active = NSColor(calibratedWhite: 0.95, alpha: 1)
    static let accent = NSColor(srgbRed: 0.65, green: 0.83, blue: 1, alpha: 1)
    static let warning = NSColor(srgbRed: 1, green: 0.73, blue: 0.49, alpha: 1)
}

@MainActor
func symbol(_ name: String, _ size: CGFloat = 15) -> NSImage? {
    NSImage(systemSymbolName: name, accessibilityDescription: nil)?
        .withSymbolConfiguration(.init(pointSize: size, weight: .regular))
}

class Pane: NSView {
    override var isFlipped: Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }
    init() { super.init(frame: .zero) }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
}

extension NSView {
    func place(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) {
        let next = NSRect(x: x, y: y, width: max(0, w), height: max(0, h))
        if frame != next { frame = next }
    }
    func add(_ views: NSView...) { for view in views { addSubview(view) } }
    func plate(_ color: NSColor, radius: CGFloat = 0) {
        wantsLayer = true
        layer?.backgroundColor = color.cgColor
        layer?.cornerRadius = radius
        layer?.cornerCurve = .continuous
        layer?.masksToBounds = true
    }
}

@MainActor func label(
    _ value: String = "", _ size: CGFloat = 12, weight: NSFont.Weight = .regular,
    color: NSColor = .labelColor, alignment: NSTextAlignment = .left
) -> NSTextField {
    let text = NSTextField(labelWithString: value)
    text.font = .systemFont(ofSize: size, weight: weight)
    text.textColor = color
    text.alignment = alignment
    text.lineBreakMode = .byTruncatingTail
    text.maximumNumberOfLines = 1
    return text
}

final class Tool: NSButton {
    var run: (() -> Void)?
    var active = false { didSet { if oldValue != active { refresh() } } }
    var prominent = false { didSet { refresh() } }
    private var hover = false
    private var tracker: NSTrackingArea?

    init(_ icon: String, _ help: String, title text: String = "", size: CGFloat = 15) {
        super.init(frame: .zero)
        isBordered = false
        focusRingType = .default
        setButtonType(.momentaryChange)
        alignment = .center
        title = text
        font = .systemFont(ofSize: 12, weight: .medium)
        if !icon.isEmpty {
            image = symbol(icon, size)
            imagePosition = text.isEmpty ? .imageOnly : .imageLeading
        }
        toolTip = help
        setAccessibilityLabel(help)
        target = self
        action = #selector(fire)
        wantsLayer = true
        layer?.cornerRadius = 8
        layer?.cornerCurve = .continuous
        refresh()
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
    @objc private func fire() { run?() }
    private func refresh() {
        contentTintColor = prominent ? .black : active || hover ? .white : .labelColor
        let color = prominent ? Theme.active : NSColor.white.withAlphaComponent(active ? 0.13 : hover ? 0.09 : 0)
        layer?.backgroundColor = color.cgColor
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracker { removeTrackingArea(tracker) }
        let area = NSTrackingArea(
            rect: .zero, options: [.activeInKeyWindow, .mouseEnteredAndExited, .inVisibleRect],
            owner: self, userInfo: nil)
        addTrackingArea(area)
        tracker = area
    }
    override func mouseEntered(with event: NSEvent) {
        hover = true
        refresh()
    }
    override func mouseExited(with event: NSEvent) {
        hover = false
        refresh()
    }
}

@MainActor final class MenuAction: NSObject {
    let run: () -> Void
    init(_ run: @escaping () -> Void) { self.run = run }
    @objc func execute() {
        guard (NSApp.delegate as? Application)?.closing != true else { return }
        run()
    }
}

@MainActor extension NSMenu {
    @discardableResult func entry(
        _ title: String, key: String = "", modifiers: NSEvent.ModifierFlags = [.command],
        checked: Bool = false, enabled: Bool = true, icon: String? = nil,
        _ run: @escaping () -> Void
    ) -> NSMenuItem {
        let handler = MenuAction(run)
        let item = NSMenuItem(title: title, action: #selector(MenuAction.execute), keyEquivalent: key)
        item.target = handler
        item.representedObject = handler
        item.keyEquivalentModifierMask = modifiers
        item.state = checked ? .on : .off
        if let icon { item.image = symbol(icon, 13) }
        item.isEnabled = enabled
        addItem(item)
        return item
    }
    func pop(under button: NSView) {
        popUp(
            positioning: nil, at: NSPoint(x: 0, y: button.isFlipped ? button.bounds.height + 4 : -4), in: button)
    }
}

final class Divider: Pane {
    override init() {
        super.init()
        plate(Theme.rule)
    }
}

final class Scroll: NSScrollView {
    init(_ view: NSView, horizontal: Bool = false) {
        super.init(frame: .zero)
        borderType = .noBorder
        drawsBackground = false
        hasVerticalScroller = !horizontal
        hasHorizontalScroller = horizontal
        autohidesScrollers = true
        scrollerStyle = .overlay
        horizontalScrollElasticity = horizontal ? .automatic : .none
        verticalScrollElasticity = horizontal ? .none : .automatic
        documentView = view
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
}
