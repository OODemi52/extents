import AppKit
import QuartzCore

/// AppKit chooses the final rectangle. The native renderer owns every pixel
/// inside it. Only the latest outstanding viewport can enter the draw queue.
final class Stage: Pane {
    let metal = CAMetalLayer()
    var active: UInt64?
    var picking = false {
        didSet { window?.invalidateCursorRects(for: self) }
    }
    var sample: ((UInt64, CGPoint) -> Void)?
    var changed: ((Double?, Bool) -> Void)?
    var onError: ((Error) -> Void)?
    private(set) var camera = Camera()
    private var pending: (UInt64, PixelSize, Placement)?
    private var drawing = false
    private var lastDisplay: (percent: Double?, picking: Bool)?
    private var lastSent: (UInt64, PixelSize, Placement)?
    private var touchToken: UInt64?
    var ready: Bool { active != nil && !isHidden }
    var scale: CGFloat { window?.backingScaleFactor ?? 2 }
    var pixelSize: PixelSize {
        PixelSize(Int((bounds.width * scale).rounded()), Int((bounds.height * scale).rounded()))
    }
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override init() {
        super.init()
        plate(Theme.canvas, radius: 16)
        layer?.borderColor = NSColor.black.withAlphaComponent(0.45).cgColor
        layer?.borderWidth = 0.6
        metal.contentsGravity = .resizeAspect
        metal.actions = ["bounds": NSNull(), "position": NSNull(), "contents": NSNull()]
        layer?.addSublayer(metal)
    }

    func refreshGeometry() {
        guard !bounds.isEmpty else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        metal.contentsScale = scale
        metal.frame = bounds
        CATransaction.commit()
        present()
    }
    override func layout() {
        super.layout()
        refreshGeometry()
    }
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        refreshGeometry()
    }

    func beginSelection() {
        active = nil
        touchToken = nil
        camera = Camera()
        picking = false
        lastSent = nil
        lastDisplay = nil
        pending = nil
        metal.isHidden = true
    }
    func show(_ token: UInt64, dimensions: [Int]) {
        guard dimensions.count == 2 else { return }
        camera.photo = PixelSize(dimensions[0], dimensions[1])
        active = token
        metal.isHidden = false
        lastSent = nil
        refreshGeometry()
    }
    func present() {
        guard let token = active, ready else { return }
        let size = pixelSize
        let state = camera.state
        let view = state.displayed(in: size, photo: camera.photo)
        let percent = view.fitted ? nil : (view.zoom * size.fit(camera.photo) * 100).rounded()
        if lastDisplay?.percent != percent || lastDisplay?.picking != picking {
            lastDisplay = (percent, picking)
            changed?(percent, picking)
        }
        if let previous = lastSent, previous == (token, size, state) { return }
        pending = (token, size, state)
        lastSent = pending
        guard !drawing else { return }
        drawing = true
        Task {
            while let (owner, viewport, position) = pending {
                pending = nil
                do {
                    _ = try await Engine.send(position.command(for: owner, in: viewport), Bool.self)
                } catch  where owner == active {
                    lastSent = nil
                    onError?(error)
                } catch {}
            }
            drawing = false
        }
    }

    func reset() {
        touchToken = nil
        camera.set(.fit)
        present()
    }
    func zoom(_ multiplier: Double, anchor: CGPoint = .zero) {
        guard ready else { return }
        touchToken = nil
        camera.set(camera.state.magnified(by: multiplier, anchor: anchor, in: pixelSize, photo: camera.photo))
        present()
    }
    func setScale(_ multiplier: Double) {
        guard ready else { return }
        let current = camera.state.displayed(in: pixelSize, photo: camera.photo)
        zoom(multiplier / (current.zoom * pixelSize.fit(camera.photo)))
    }
    func toggle(_ anchor: CGPoint = .zero) {
        guard ready else { return }
        if camera.state.fitted { zoom(3 / 0.97, anchor: anchor) } else { reset() }
    }
    func cancelPointer() {
        touchToken = nil
        camera.set(camera.state)
        picking = false
        present()
    }

    private func point(_ e: NSEvent) -> CGPoint {
        let p = convert(e.locationInWindow, from: nil)
        return CGPoint(x: p.x * scale, y: p.y * scale)
    }
    private func anchor(_ e: NSEvent) -> CGPoint {
        let p = point(e)
        return CGPoint(x: 2 * p.x / pixelSize.w - 1, y: 1 - 2 * p.y / pixelSize.h)
    }
    override func resetCursorRects() {
        addCursorRect(bounds, cursor: picking ? .crosshair : camera.state.fitted ? .arrow : .openHand)
    }
    override func mouseDown(with e: NSEvent) {
        guard ready else { return }
        window?.makeFirstResponder(self)
        touchToken = active
        camera.begin(point(e))
    }
    override func mouseDragged(with e: NSEvent) {
        guard touchToken != nil, touchToken == active, !picking else { return }
        camera.drag(point(e), size: pixelSize)
        if camera.dragged {
            NSCursor.closedHand.set()
            present()
        }
    }
    override func mouseUp(with e: NSEvent) {
        defer {
            touchToken = nil
            window?.invalidateCursorRects(for: self)
        }
        guard let token = active, touchToken == token, camera.release(),
            bounds.contains(convert(e.locationInWindow, from: nil))
        else { return }
        if picking {
            if !drawing { sample?(token, point(e)) }
        } else {
            toggle(anchor(e))
        }
    }
    override func magnify(with event: NSEvent) {
        zoom(max(0.1, 1 + event.magnification), anchor: anchor(event))
    }
    override func scrollWheel(with event: NSEvent) {
        guard ready else { return }
        if event.hasPreciseScrollingDeltas && !event.modifierFlags.contains(.command) && !camera.state.fitted {
            touchToken = nil
            camera.set(
                camera.state.panned(
                    event.scrollingDeltaX * scale, event.scrollingDeltaY * scale,
                    in: pixelSize, photo: camera.photo))
            present()
        } else if event.scrollingDeltaY != 0 {
            let amount =
                event.hasPreciseScrollingDeltas
                ? exp(event.scrollingDeltaY * 0.005) : (event.scrollingDeltaY > 0 ? 1.1 : 0.9)
            zoom(amount, anchor: anchor(event))
        }
    }
}
