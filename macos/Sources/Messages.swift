import Foundation

// Messages crossing the native bridge. File import uses a separate entry point.
enum OperationName: String, Encodable, Sendable {
    case thumbnail, metadata, annotate, select, preview, develop, edit, save, view, clipping
    case sample, illuminant, scope, gamut, checkpoint, checkpoints
    case removeCheckpoint = "remove_checkpoint"
    case cacheSize = "cache_size"
    case clearCache = "clear_cache"
}

struct Command: Encodable, Sendable {
    let op: OperationName
    var id: UInt64?
    var token, serial: UInt64?
    var recipe: Recipe?
    var width, height: Int?
    var basis: [Int]?
    var zoom, x, y: Double?
    var shadows, highlights: Bool?
    var ids: [UInt64]?
    var rating: Int?
    var flag: String?
    var kind: ScopeKind?
    var label: String?
    var checkpoint: Int64?
    var viewport: Placement?
}

struct EditorError: LocalizedError, Sendable {
    let message: String
    var errorDescription: String? { message }
}
