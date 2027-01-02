import AppKit

/// A continuous NSSlider with a fine-drag modifier. A moving inspector must
/// never contribute to a drag, so integrate events in screen coordinates.
final class AdjustmentSlider: NSSlider {
    let field: Adjustment
    var change: ((Double, Bool) -> Void)?
    var finished: (() -> Void)?
    var reset: (() -> Void)?
    private var gesture: (x: Double, fraction: Double, width: Double)?

    init(_ field: Adjustment) {
        self.field = field
        super.init(frame: .zero)
        minValue = field.limits.lowerBound
        maxValue = field.limits.upperBound
        isContinuous = true
        setAccessibilityLabel(field.rawValue.capitalized)
        target = self
        action = #selector(commitAccessibleChange)
        toolTip = "Drag to adjust, hold Shift for fine control or double-click to reset."
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
    override var acceptsFirstResponder: Bool { isEnabled }

    override func draw(_ dirtyRect: NSRect) {
        let y = bounds.midY
        let track = NSRect(x: 0, y: y - 2, width: bounds.width, height: 4)
        let clip = NSBezierPath(roundedRect: track, xRadius: 2, yRadius: 2)
        NSGraphicsContext.saveGraphicsState()
        clip.addClip()
        let colors: [NSColor]
        switch field {
        case .temperature: colors = [.systemBlue, .lightGray, .systemOrange]
        case .tint: colors = [.systemGreen, .lightGray, .systemPink]
        case .vibrance, .saturation:
            colors = [.darkGray, .gray, .lightGray, .systemRed, .systemOrange, .systemGreen, .systemBlue]
        default: colors = [NSColor(white: 0.28, alpha: 1), NSColor(white: 0.76, alpha: 1)]
        }
        NSGradient(colors: colors)?.draw(in: track, angle: 0)
        NSGraphicsContext.restoreGraphicsState()
        let x = 10 + max(0, bounds.width - 20) * field.fraction(doubleValue)
        let thumb = NSBezierPath(
            roundedRect: NSRect(x: x - 10, y: y - 4, width: 20, height: 8), xRadius: 4, yRadius: 4)
        NSColor(white: 0.62, alpha: 1).setFill()
        thumb.fill()
        (gesture == nil ? NSColor.white : Theme.accent).setStroke()
        thumb.lineWidth = gesture == nil ? 0.8 : 1.8
        thumb.stroke()
        if !isEnabled {
            Theme.solid.withAlphaComponent(0.58).setFill()
            bounds.fill()
        }
    }

    private func set(_ value: Double, dragging: Bool) {
        guard isEnabled else { return }
        doubleValue = field.clamped(value)
        needsDisplay = true
        change?(doubleValue, dragging)
    }
    @objc private func commitAccessibleChange() { set(doubleValue, dragging: false) }
    override func accessibilityPerformIncrement() -> Bool {
        guard isEnabled else { return false }
        set(doubleValue + field.step, dragging: false)
        return true
    }
    override func accessibilityPerformDecrement() -> Bool {
        guard isEnabled else { return false }
        set(doubleValue - field.step, dragging: false)
        return true
    }
    override func keyDown(with event: NSEvent) {
        guard isEnabled else { return }
        let direction: Double
        switch event.keyCode {
        case 123, 125: direction = -1
        case 124, 126: direction = 1
        case 115:
            set(minValue, dragging: false)
            return
        case 119:
            set(maxValue, dragging: false)
            return
        case 51:
            reset?()
            return
        default:
            super.keyDown(with: event)
            return
        }
        let amount = field.step * (event.modifierFlags.contains(.shift) ? 10 : 1)
        set(doubleValue + direction * amount, dragging: false)
    }
    override func mouseDown(with event: NSEvent) {
        guard isEnabled, let window else { return }
        window.makeFirstResponder(self)
        if event.clickCount == 2 {
            reset?()
            return
        }
        let x = Double(convert(event.locationInWindow, from: nil).x)
        let width = max(1, Double(bounds.width) - 20)
        let t = field.fraction(doubleValue)
        let start = abs(10 + t * width - x) <= 12 ? t : min(1, max(0, (x - 10) / width))
        let screenX = Double(window.convertPoint(toScreen: event.locationInWindow).x)
        gesture = (screenX, start, width)
        if start != t { set(field.value(at: start), dragging: true) }
        needsDisplay = true
    }
    override func mouseDragged(with event: NSEvent) {
        guard let origin = gesture, let window, isEnabled else { return }
        let x = Double(window.convertPoint(toScreen: event.locationInWindow).x)
        let scale = event.modifierFlags.contains(.shift) ? 0.1 : 1
        let fraction = min(1, max(0, origin.fraction + (x - origin.x) / origin.width * scale))
        gesture = (x, fraction, origin.width)
        set(field.value(at: fraction), dragging: true)
    }
    override func mouseUp(with event: NSEvent) { endInteraction() }
    func endInteraction() {
        guard gesture != nil else { return }
        gesture = nil
        finished?()
        needsDisplay = true
    }
    override func scrollWheel(with event: NSEvent) { nextResponder?.scrollWheel(with: event) }
}

final class AdjustmentRow: Pane, NSTextFieldDelegate {
    let slider: AdjustmentSlider
    let readout = NSTextField()
    private let caption: NSTextField
    var apply: ((Adjustment, Double, Bool) -> Void)?

    init(_ field: Adjustment) {
        slider = AdjustmentSlider(field)
        caption = label(field.rawValue.capitalized, 12.5)
        super.init()
        readout.alignment = .right
        readout.isBordered = false
        readout.drawsBackground = false
        readout.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        readout.delegate = self
        readout.setAccessibilityLabel(field.rawValue.capitalized + " value")
        readout.toolTip = "Enter a value"
        add(caption, readout, slider)
        slider.change = { [weak self] value, dragging in
            self?.readout.stringValue = field.text(value)
            self?.apply?(field, value, dragging)
        }
    }
    func show(_ value: Double, enabled: Bool) {
        if slider.isEnabled != enabled || readout.isEnabled != enabled {
            slider.isEnabled = enabled
            readout.isEnabled = enabled
            if !enabled { slider.endInteraction() }
            caption.textColor = enabled ? .labelColor : .disabledControlTextColor
        }
        if slider.doubleValue != value {
            slider.doubleValue = value
            slider.needsDisplay = true
        }
        if readout.currentEditor() == nil {
            let text = slider.field.text(value)
            if readout.stringValue != text { readout.stringValue = text }
        }
    }
    override func layout() {
        super.layout()
        let w = bounds.width
        caption.place(0, 0, w - 78, 18)
        readout.place(w - 78, 0, 79, 18)
        slider.place(0, 17, w, 21)
    }
    func controlTextDidEndEditing(_ obj: Notification) {
        let text = readout.stringValue.replacingOccurrences(of: "K", with: "")
            .replacingOccurrences(of: ",", with: ".").trimmingCharacters(in: .whitespaces)
        guard let n = Double(text), n.isFinite, readout.isEnabled else {
            readout.stringValue = slider.field.text(slider.doubleValue)
            return
        }
        let value = slider.field.clamped(n)
        show(value, enabled: true)
        apply?(slider.field, value, false)
    }
}
