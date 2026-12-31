import CoreGraphics
import Foundation

/// The same sparse grid used in the React inspector. Each sample contains both
/// adjusted and display RGB in linear sRGB followed by source alpha.
struct GamutSamples: Decodable, Sendable {
    let samples: [[Double]]
}

struct CubeCamera: Sendable, Equatable {
    var yaw = 0.66
    var tilt = 0.46
    var output = false

    mutating func orbit(dx: CGFloat, dy: CGFloat) {
        yaw += dx * 0.014
        tilt = max(-1.5, min(1.5, tilt + dy * 0.014))
    }

    static func axis(_ value: Double) -> Double {
        let tail = 0.23
        if value < 0 { return tail * value / (tail - value) }
        if value > 1 { return 1 + tail * (value - 1) / (tail + value - 1) }
        return value
    }

    /// Called on a low-priority worker. Dragging reprojects cached samples. No
    /// further GPU read or recipe change is involved.
    func draw(_ data: GamutSamples) -> CGImage? {
        let edge = 432
        guard data.samples.count <= 64 * 64,
            let colorSpace = CGColorSpace(name: CGColorSpace.sRGB),
            let ctx = CGContext(
                data: nil, width: edge, height: edge, bitsPerComponent: 8,
                bytesPerRow: 0, space: colorSpace, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return nil }
        let c = cos(yaw)
        let s = sin(yaw)
        let t = sin(tilt)
        let u = cos(tilt)
        let scale = Double(edge) * 0.506
        func project(_ a: Double, _ b: Double, _ d: Double) -> (CGPoint, Double) {
            let r = Self.axis(a) - 0.5
            let g = Self.axis(b) - 0.5
            let blue = Self.axis(d) - 0.5
            let depth = r * s + blue * c
            return (
                CGPoint(x: 216 + scale * (r * c - blue * s), y: 216 + scale * (u * g - t * depth)),
                u * depth + t * g
            )
        }
        let corners = (0..<8).map { project(Double($0 & 1), Double(($0 >> 1) & 1), Double(($0 >> 2) & 1)) }
        func drawEdges(front: Bool) {
            ctx.setLineWidth(front ? 2.5 : 1.75)
            for k in 0..<8 {
                for axis in [1, 2, 4] where k & axis == 0 {
                    let a = corners[k]
                    let b = corners[k + axis]
                    guard (a.1 + b.1 > 0) == front else { continue }
                    if k == 0 {
                        ctx.setStrokeColor(
                            red: axis == 1 ? 1 : 0.43, green: axis == 2 ? 1 : 0.49,
                            blue: axis == 4 ? 1 : 0.41, alpha: 0.98)
                    } else {
                        ctx.setStrokeColor(gray: 0.85, alpha: front ? 0.83 : 0.45)
                    }
                    ctx.strokeLineSegments(between: [a.0, b.0])
                }
            }
        }
        drawEdges(front: false)
        let offset = output ? 3 : 0
        func encoded(_ x: Double) -> CGFloat {
            let v = max(0, min(1, x))
            return v <= 0.0031308 ? 12.92 * v : 1.055 * pow(v, 1 / 2.4) - 0.055
        }
        var cloud = [(CGPoint, Double, CGColor)]()
        for sample in data.samples where sample.count == 7 && sample.allSatisfy(\.isFinite) && sample[6] > 0 {
            let r = sample[offset]
            let g = sample[offset + 1]
            let b = sample[offset + 2]
            let low = min(r, g, b)
            let high = max(r, g, b)
            let alpha = min(1, sample[6])
            let (location, z) = project(r, g, b)
            let fill: CGColor
            if low < -0.000002 * max(1, abs(low), abs(high)) {
                fill = CGColor(srgbRed: 0.93, green: 0.58, blue: 0.77, alpha: alpha)
            } else if high > 1.000002 {
                fill = CGColor(srgbRed: 0.96, green: 0.75, blue: 0.47, alpha: alpha)
            } else {
                fill = CGColor(srgbRed: encoded(r), green: encoded(g), blue: encoded(b), alpha: alpha)
            }
            cloud.append((location, z, fill))
        }
        for (p, _, color) in cloud.sorted(by: { $0.1 < $1.1 }) {
            ctx.setFillColor(color)
            ctx.fillEllipse(in: CGRect(x: p.x - 2.3, y: p.y - 2.3, width: 4.6, height: 4.6))
        }
        drawEdges(front: true)
        return ctx.makeImage()
    }
}
