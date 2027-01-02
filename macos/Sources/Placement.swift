import Foundation

struct PixelSize: Equatable, Codable, Sendable {
    let width, height: Int

    init(_ w: Int, _ h: Int) {
        width = max(1, w)
        height = max(1, h)
    }
    var w: Double { Double(width) }
    var h: Double { Double(height) }
    func fit(_ photo: Self) -> Double { min(w / photo.w, h / photo.h) }
}

/// View-only state. The Rust viewer projects the same basis while drawing and picking.
/// Keep an unclipped gesture across resizes and rebase only when input takes over.
struct Placement: Equatable, Codable, Sendable {
    var basis: PixelSize?
    var zoom = 0.97
    var x = 0.0, y = 0.0

    static let fit = Placement()
    var fitted: Bool { basis == nil }

    func displayed(in size: PixelSize, photo: PixelSize) -> Placement {
        guard let basis else { return self }
        let scale = basis.fit(photo) * zoom
        let maxX = max(0, photo.w * scale / size.w - 1)
        let maxY = max(0, photo.h * scale / size.h - 1)
        return Placement(
            basis: size, zoom: scale / size.fit(photo),
            x: min(maxX, max(-maxX, x * basis.w / size.w)),
            y: min(maxY, max(-maxY, y * basis.h / size.h)))
    }

    func panned(_ dx: Double, _ dy: Double, in size: PixelSize, photo: PixelSize) -> Placement {
        guard !fitted else { return self }
        var next = displayed(in: size, photo: photo)
        next.x += 1.5 * dx / size.w
        next.y -= 1.5 * dy / size.h
        return next.displayed(in: size, photo: photo)
    }

    func magnified(by multiplier: Double, anchor: CGPoint, in size: PixelSize, photo: PixelSize) -> Placement {
        var next = displayed(in: size, photo: photo)
        let desired = next.zoom * multiplier
        let newZoom = multiplier > 1 ? max(next.zoom, min(desired, 30)) : min(next.zoom, max(desired, 0.01))
        if abs(newZoom - 0.97) < 0.005 { return .fit }
        let factor = newZoom / next.zoom
        next.basis = size
        next.x = anchor.x + (next.x - anchor.x) * factor
        next.y = anchor.y + (next.y - anchor.y) * factor
        next.zoom = newZoom
        return next.displayed(in: size, photo: photo)
    }

    func command(for token: UInt64, in size: PixelSize) -> Command {
        Command(
            op: .view, token: token, width: size.width, height: size.height,
            basis: basis.map { [$0.width, $0.height] }, zoom: zoom, x: x, y: y)
    }
}

/// A new zoom owns any held pointer. Releasing the old pointer cannot
/// switch a completed Fit back into manual zoom.
struct Camera {
    private(set) var state = Placement.fit
    private(set) var last: CGPoint?
    private(set) var dragged = false
    var photo = PixelSize(1, 1)

    mutating func set(_ placement: Placement) {
        last = nil
        dragged = false
        state = placement
    }
    mutating func begin(_ point: CGPoint) {
        last = point
        dragged = false
    }
    mutating func drag(_ point: CGPoint, size: PixelSize) {
        guard let old = last else { return }
        let dx = point.x - old.x
        let dy = point.y - old.y
        guard dragged || hypot(dx, dy) >= 2 else { return }
        dragged = true
        last = point
        state = state.panned(dx, dy, in: size, photo: photo)
    }
    mutating func release() -> Bool {
        defer {
            last = nil
            dragged = false
        }
        return last != nil && !dragged
    }
}
