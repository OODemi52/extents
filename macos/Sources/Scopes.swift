import AppKit

/// One active query and one trailing refresh. Changing the image, mode or edit
/// invalidates a pending result, including an error from the previous selection.
final class ScopePlot: Pane {
    private var counts = [UInt32]()
    private var refreshTask: Task<Void, Never>?
    private var request: Edit?
    private var ticket: UInt64 = 0
    private(set) var image: CGImage?
    private(set) var mode: ScopeMode = .density(.histogram)
    private var luma = false
    private var skinGuide = false
    private var zoom = 1.0
    private var camera = CubeCamera()
    private var samples: GamutSamples?
    private var projecting = false
    private var revision = UInt64(0)
    var changed: (ScopeMode) -> Void = { _ in }

    override init() {
        super.init()
        plate(Theme.canvas, radius: 6)
        setAccessibilityElement(true)
        setAccessibilityRole(.image)
        setAccessibilityLabel(mode.title)
        toolTip = "Click to choose a scope"
    }

    private func clear() {
        counts = []
        image = nil
        samples = nil
        revision &+= 1
        needsDisplay = true
    }

    func refresh(_ edit: Edit?) {
        if request?.token != edit?.token || edit == nil { clear() }
        request = edit
        ticket &+= 1
        guard refreshTask == nil, edit != nil else { return }
        refreshTask = Task {
            defer { refreshTask = nil }
            while let current = request {
                try? await Task.sleep(for: .milliseconds(55))
                guard request == current else { continue }
                let seq = ticket
                let selected = mode
                let mono = luma
                do {
                    if let k = selected.measurement {
                        let payload = try await Engine.send(
                            Command(op: .scope, token: current.token, kind: k), Scope.self)
                        guard ticket == seq else { continue }
                        guard payload.kind == k else { throw EditorError(message: "Scope type changed.") }
                        if k == .histogram {
                            counts = payload.counts
                        } else {
                            let rendered = await Task.detached(priority: .utility) {
                                ScopeImage.render(payload, mode: selected, luma: mono)
                            }.value
                            guard ticket == seq else { continue }
                            image = rendered
                        }
                        toolTip = selected.title + " · Click for options"
                    } else {
                        let cloud = try await Engine.send(
                            Command(op: .gamut, token: current.token), GamutSamples.self)
                        guard ticket == seq else { continue }
                        samples = cloud
                        project()
                    }
                    needsDisplay = true
                } catch {
                    guard ticket == seq else { continue }
                    clear()
                    toolTip = error.localizedDescription
                }
                return
            }
        }
    }

    /// Coalesce a stream of orbit events into one calculation and its latest successor.
    private func project() {
        revision &+= 1
        toolTip =
            (camera.output ? "Display output" : "Adjusted")
            + " · Drag to rotate, right-click for options. Pink indicates negative samples. Amber indicates over white."
        guard !projecting, samples != nil else { return }
        projecting = true
        Task {
            defer { projecting = false }
            while let data = samples, mode == .cube {
                let identity = revision
                let view = camera
                let frame = await Task.detached(priority: .utility) { view.draw(data) }.value
                guard identity == revision else { continue }
                image = frame
                needsDisplay = true
                return
            }
        }
    }

    func choose(_ next: ScopeMode) {
        mode = next
        zoom = 1
        setAccessibilityLabel(mode.title)
        clear()
        changed(next)
        refresh(request)
    }

    func choices() -> NSMenu {
        let menu = NSMenu()
        menu.autoenablesItems = false
        for item in ScopeMode.all {
            menu.entry(item.title, checked: mode == item) { [weak self] in self?.choose(item) }
        }
        menu.addItem(.separator())
        if mode == .density(.histogram) || mode == .density(.waveform) {
            menu.entry("Luminance only", checked: luma) { [weak self] in
                guard let self else { return }
                luma.toggle()
                if mode == .density(.waveform) { refresh(request) }
                needsDisplay = true
            }
        }
        if mode == .cube {
            menu.entry("Display output", checked: camera.output) { [weak self] in
                self?.camera.output.toggle()
                self?.project()
            }
            menu.entry("Reset rotation") { [weak self] in
                guard let self else { return }
                camera = CubeCamera(output: camera.output)
                project()
            }
        }
        if mode == .density(.vectorscope) {
            menu.entry("Skin tone guide", checked: skinGuide) { [weak self] in
                self?.skinGuide.toggle()
                self?.needsDisplay = true
            }
        }
        if mode.square {
            for factor in [1.0, 1.5, 2, 3] {
                menu.entry(String(format: "%g×", factor), checked: zoom == factor) { [weak self] in
                    self?.zoom = factor
                    self?.needsDisplay = true
                }
            }
        }
        return menu
    }

    override func menu(for event: NSEvent) -> NSMenu? { choices() }
    override func mouseDown(with e: NSEvent) {
        if mode != .cube { NSMenu.popUpContextMenu(choices(), with: e, for: self) }
    }
    override func mouseDragged(with e: NSEvent) {
        guard mode == .cube else { return }
        camera.orbit(dx: e.deltaX, dy: e.deltaY)
        project()
    }

    private func guides(in box: CGRect, ctx: CGContext) {
        func point(_ x: Double, _ y: Double) -> CGPoint {
            CGPoint(x: box.minX + box.width * x, y: box.minY + box.height * y)
        }
        ctx.setLineWidth(0.75)
        ctx.setStrokeColor(NSColor.white.withAlphaComponent(0.30).cgColor)
        switch mode {
        case .parade:
            for t in [1.0 / 3, 2.0 / 3] { ctx.strokeLineSegments(between: [point(t, 0), point(t, 1)]) }
        case .density(.vectorscope):
            for k in [0.25, 0.5, 0.75, 1] {
                ctx.strokeEllipse(in: box.insetBy(dx: box.width * (1 - k) / 2, dy: box.height * (1 - k) / 2))
            }
            if skinGuide {
                let a = 123 * Double.pi / 180
                ctx.setLineDash(phase: 0, lengths: [3, 3])
                ctx.setStrokeColor(NSColor.systemOrange.cgColor)
                ctx.strokeLineSegments(between: [point(0.5, 0.5), point(0.5 + 0.5 * cos(a), 0.5 + 0.5 * sin(a))])
            }
        case .density(.cieXY), .density(.cieUV):
            func xy(_ x: Double, _ y: Double) -> CGPoint {
                if mode == .density(.cieXY) { return point(x / 0.8, y / 0.9) }
                let d = (3 - 2 * x + 12 * y) * 0.65
                return point(4 * x / d, 9 * y / d)
            }
            let red = xy(0.64, 0.33)
            let green = xy(0.30, 0.60)
            let blue = xy(0.15, 0.06)
            ctx.strokeLineSegments(between: [red, green, green, blue, blue, red])
            let white = xy(0.3127, 0.329)
            ctx.strokeEllipse(in: CGRect(x: white.x - 2, y: white.y - 2, width: 4, height: 4))
        default: break
        }
    }

    override func draw(_ rect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let r = bounds.insetBy(dx: 5, dy: 5)
        guard r.width > 0 && r.height > 0 else { return }
        ctx.saveGState()
        defer { ctx.restoreGState() }
        ctx.translateBy(x: r.minX, y: r.maxY)
        ctx.scaleBy(x: 1, y: -1)
        ctx.clip(to: CGRect(origin: .zero, size: r.size))
        ctx.setStrokeColor(Theme.rule.cgColor)
        ctx.setLineWidth(0.5)
        if mode != .cube {
            for n in 1..<4 {
                let x = CGFloat(n) * r.width / 4
                let y = CGFloat(n) * r.height / 4
                ctx.strokeLineSegments(between: [
                    CGPoint(x: x, y: 0), CGPoint(x: x, y: r.height),
                    CGPoint(x: 0, y: y), CGPoint(x: r.width, y: y),
                ])
            }
        }
        if let image {
            let w = mode.square ? min(r.width, r.height) * zoom : r.width
            let h = mode.square ? w : r.height
            let box = CGRect(x: (r.width - w) / 2, y: (r.height - h) / 2, width: w, height: h)
            if mode != .cube { ctx.setBlendMode(.screen) }
            ctx.draw(image, in: box)
            guides(in: box, ctx: ctx)
            return
        }
        guard counts.count == 1024 else { return }
        let colors: [NSColor] = [.systemRed, .systemGreen, .systemBlue, .lightGray]
        let peak = Double(max(1, counts.prefix(luma ? 1024 : 768).max() ?? 1))
        ctx.setBlendMode(.screen)
        for k in (luma ? 3..<4 : 0..<3) {
            let path = CGMutablePath()
            path.move(to: .zero)
            for i in 0..<256 {
                let y = sqrt(Double(counts[k * 256 + i]) / peak) * r.height
                path.addLine(to: CGPoint(x: r.width * CGFloat(i) / 255, y: y))
            }
            path.addLine(to: CGPoint(x: r.width, y: 0))
            ctx.addPath(path)
            ctx.setFillColor(colors[k].withAlphaComponent(0.26).cgColor)
            ctx.setStrokeColor(colors[k].withAlphaComponent(0.92).cgColor)
            ctx.setLineWidth(0.85)
            ctx.drawPath(using: .fillStroke)
        }
    }
}
