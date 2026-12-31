import CoreGraphics
import Foundation

/// A parade uses the three existing waveform planes. It never asks the renderer
/// to draw the photo a second time or sends a UI-only mode to Rust.
enum ScopeMode: Hashable, Sendable {
    case density(ScopeKind)
    case parade
    case cube

    static let all: [Self] = [
        .density(.histogram), .density(.waveform), .parade,
        .density(.vectorscope), .density(.cieXY), .density(.cieUV), .cube,
    ]

    var title: String {
        switch self {
        case .density(let k): k.title
        case .parade: "RGB parade"
        case .cube: "3D RGB cube"
        }
    }
    var square: Bool {
        self != .density(.histogram) && self != .density(.waveform) && self != .parade
    }
    var measurement: ScopeKind? {
        switch self {
        case .density(let k): k
        case .parade: .waveform
        case .cube: nil
        }
    }
}

enum ScopeImage {
    /// Color here labels occupied chromaticity bins. Brightness is log density,
    /// never a reconstruction of source luminance.
    private static func chroma(_ kind: ScopeKind, _ u: Double, _ v: Double) -> SIMD3<Double> {
        if kind == .vectorscope {
            let r = 1.5748 * (v - 0.5)
            let b = 1.8556 * (u - 0.5)
            let rgb = SIMD3(r, -(0.2126 * r + 0.0722 * b) / 0.7152, b)
            return 1 + (rgb - rgb.max()) / max(1, rgb.max() - rgb.min())
        }
        var x = u * 0.8
        var y = v * 0.9
        if kind == .cieUV {
            let d = 6 * u * 0.65 - 16 * v * 0.65 + 12
            x = 9 * u * 0.65 / d
            y = 4 * v * 0.65 / d
        }
        let z = 1 - x - y
        let rgb = SIMD3(
            3.24096994 * x - 1.53738318 * y - 0.49861076 * z,
            -0.96924364 * x + 1.8759675 * y + 0.04155506 * z,
            0.05563008 * x - 0.20397696 * y + 1.05697151 * z)
        func display(_ c: Double) -> Double {
            let a = max(0, c) / max(rgb.max(), 1e-12)
            return a <= 0.0031308 ? 12.92 * a : 1.055 * pow(a, 1 / 2.4) - 0.055
        }
        return SIMD3(display(rgb.x), display(rgb.y), display(rgb.z))
    }

    static func render(_ data: Scope, mode: ScopeMode, luma: Bool) -> CGImage? {
        let w = data.binWidth
        let h = data.binHeight
        guard w > 0, h > 0, w <= 2048, h <= 2048, mode.measurement == data.kind else { return nil }
        let pixels = w * h
        let wave = data.kind == .waveform
        guard data.counts.count == pixels * (wave ? 4 : 1) else { return nil }
        let mono = wave && luma && mode != .parade
        let planes = mono ? (3..<4) : (0..<(wave ? 3 : 1))
        let peak = max(1, data.counts[(planes.lowerBound * pixels)..<(planes.upperBound * pixels)].max() ?? 1)
        let gain = 255 / log1p(Double(peak))
        let width = mode == .parade ? 3 * w : w
        var bytes = [UInt8](repeating: 0, count: width * h * 4)
        for i in 0..<pixels {
            let p = ((h - 1 - i / w) * width + i % w) * 4
            for k in planes {
                let n = data.counts[k * pixels + i]
                guard n > 0 else { continue }
                let intensity = log1p(Double(n)) * gain
                if wave && !mono {
                    bytes[p + k + (mode == .parade ? 4 * k * w : 0)] = UInt8(clamping: Int(intensity.rounded()))
                } else {
                    let rgb =
                        mono
                        ? SIMD3<Double>(repeating: 1)
                        : chroma(data.kind, (Double(i % w) + 0.5) / Double(w), (Double(i / w) + 0.5) / Double(h))
                    for j in 0..<3 { bytes[p + j] = UInt8(clamping: Int((rgb[j] * intensity).rounded())) }
                }
            }
        }
        guard let source = CGDataProvider(data: Data(bytes) as CFData),
            let space = CGColorSpace(name: CGColorSpace.sRGB)
        else { return nil }
        return CGImage(
            width: width, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: 4 * width,
            space: space, bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue),
            provider: source, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }
}
