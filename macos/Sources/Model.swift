import Foundation

struct Photo: Codable, Identifiable, Equatable, Sendable {
    let id: UInt64
    let path: String
    let size: Int64
    let modified: TimeInterval
    var rating: Int
    var flag: String
    var edited: Bool

    var url: URL { URL(fileURLWithPath: path) }
    var name: String { url.lastPathComponent }
    var type: String { url.pathExtension.uppercased() }
    var folder: String { url.deletingLastPathComponent().lastPathComponent }
}

enum Illuminant: String, Codable, CaseIterable, Sendable {
    case asShot = "as_shot"
    case auto, daylight, cloudy, shade, tungsten, fluorescent, flash, custom
    var title: String { self == .asShot ? "As Shot" : rawValue.capitalized }
}

struct WhiteBalance: Codable, Equatable, Sendable {
    var mode: Illuminant
    var kelvin: Double?
    var tint: Double?
}

struct SourceBalance: Codable, Sendable {
    let mode: Illuminant
    let kelvin, tint, asShotKelvin, asShotTint: Double
    let cameraCalibrated: Bool
}

enum Adjustment: String, CaseIterable, Sendable {
    case exposure, contrast, highlights, shadows, whites, blacks
    case temperature, tint, vibrance, saturation

    var limits: ClosedRange<Double> {
        switch self {
        case .exposure: return -5...5
        case .temperature: return 2000...50000
        case .tint: return -150...150
        default: return -100...100
        }
    }

    var step: Double { self == .exposure ? 0.01 : 1 }
    var balance: Bool { self == .temperature || self == .tint }

    func clamped(_ value: Double) -> Double {
        let n = min(limits.upperBound, max(limits.lowerBound, value))
        return (n / step).rounded() * step
    }

    func text(_ value: Double) -> String {
        switch self {
        case .temperature: return "\(Int(value.rounded())) K"
        case .exposure: return String(format: "%.2f", value)
        default: return String(Int(value.rounded()))
        }
    }

    // Match the existing slider's photographic scale. Linear Kelvin makes
    // the daylight range occupy only a few pixels at the left end.
    private static let span = 1 - pow(25.0, -1.0 / 6)
    func fraction(_ value: Double) -> Double {
        let n = clamped(value)
        if self == .temperature { return (1 - pow(n / 2000, -1.0 / 6)) / Self.span }
        return (n - limits.lowerBound) / (limits.upperBound - limits.lowerBound)
    }
    func value(at fraction: Double) -> Double {
        let t = min(1, max(0, fraction))
        if self == .temperature { return clamped(2000 * pow(1 - t * Self.span, -6)) }
        return clamped(limits.lowerBound + t * (limits.upperBound - limits.lowerBound))
    }
}

struct Recipe: Codable, Equatable, Sendable {
    var exposure_ev = 0.0, contrast = 0.0, highlights = 0.0, shadows = 0.0
    var whites = 0.0, blacks = 0.0, temperature = 0.0, tint = 0.0
    var white_balance: WhiteBalance?
    var vibrance = 0.0, saturation = 0.0

    func value(_ field: Adjustment, _ source: SourceBalance?) -> Double {
        switch field {
        case .exposure: return exposure_ev
        case .contrast: return contrast
        case .highlights: return highlights
        case .shadows: return shadows
        case .whites: return whites
        case .blacks: return blacks
        case .vibrance: return vibrance
        case .saturation: return saturation
        case .temperature: return white_balance?.kelvin ?? source?.kelvin ?? 5200
        case .tint: return white_balance?.tint ?? source?.tint ?? 0
        }
    }

    mutating func setBalance(_ white: WhiteBalance) {
        // Absolute illuminants supersede both legacy relative axes as one edit.
        temperature = 0
        tint = 0
        white_balance = white
    }

    mutating func adjust(_ field: Adjustment, to amount: Double, source: SourceBalance?) {
        guard amount.isFinite else { return }
        let number = field.clamped(amount)
        switch field {
        case .exposure: exposure_ev = number
        case .contrast: contrast = number
        case .highlights: highlights = number
        case .shadows: shadows = number
        case .whites: whites = number
        case .blacks: blacks = number
        case .vibrance: vibrance = number
        case .saturation: saturation = number
        case .temperature, .tint:
            guard source != nil else { return }
            let k = field == .temperature ? number : value(.temperature, source)
            let t = field == .tint ? number : value(.tint, source)
            setBalance(WhiteBalance(mode: .custom, kelvin: k, tint: t))
        }
    }
}

struct Selection: Decodable, Sendable {
    let token: UInt64
    let recipe: Recipe
    let legacy: Double?
    let edited: Bool
}

struct Development: Decodable, Sendable {
    let profileFallback: Bool
    let dimensions: [Int]
}

struct Saved: Decodable, Sendable {
    let serial: UInt64
    let dirty, edited: Bool
}

struct Metadata: Decodable, Sendable {
    let make, model, lensMake, lensModel: String?
    let iso, width, height, orientation: Int?
    let shutterSpeed, aperture, focalLength, exposureBias: Double?
    let dateTaken: String?
    let gpsLat, gpsLon: Double?
}

enum ScopeKind: String, Codable, CaseIterable, Sendable {
    case histogram, waveform, vectorscope
    case cieXY = "cie_xy"
    case cieUV = "cie_uv"
    var title: String {
        switch self {
        case .cieXY: return "CIE xy"
        case .cieUV: return "CIE u′v′"
        default: return rawValue.capitalized
        }
    }
}

struct Scope: Decodable, Sendable {
    var kind: ScopeKind
    let binWidth, binHeight: Int
    let counts: [UInt32]
}

struct Artifact: Decodable, Sendable {
    let path: String
    let width, height: Int
}

struct Checkpoint: Decodable, Sendable {
    let id: Int64
    let label: String
    let editRecipe: Recipe
    let artifacts: [Artifact]
}
