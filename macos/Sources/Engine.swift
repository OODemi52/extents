import Foundation
import QuartzCore

private struct Reply<T: Decodable>: Decodable {
    var error: String?
    var result: T?
}

/// Only the layer address crosses queues. Its owner stays on the main actor.
enum Engine {
    @MainActor private static var retainedLayer: CAMetalLayer?
    private static let renderer = DispatchQueue(label: "extents.draw", qos: .userInteractive)
    private static let imports = DispatchQueue(label: "extents.import", qos: .userInitiated)
    private static let io = DispatchQueue(label: "extents.files", qos: .userInitiated)
    private static let analysis = DispatchQueue(label: "extents.scope", qos: .utility)
    private static let development = DispatchQueue(label: "extents.develop", qos: .userInitiated)
    private static let previews = DispatchQueue(label: "extents.proxy", qos: .userInitiated)
    private static let thumbnails: OperationQueue = {
        let q = OperationQueue()
        q.name = "extents.thumbnails"
        q.maxConcurrentOperationCount = 4
        q.qualityOfService = .userInitiated
        return q
    }()

    private static func copyReply(_ ptr: UnsafeMutablePointer<CChar>?) throws -> Data {
        guard let ptr else { throw EditorError(message: "No response from the renderer.") }
        defer { extents_release(ptr) }
        return Data(bytes: ptr, count: strlen(ptr))
    }

    private static func decode<T: Decodable>(_ ptr: UnsafeMutablePointer<CChar>?, _ type: T.Type) throws -> T {
        let reply = try JSONDecoder().decode(Reply<T>.self, from: copyReply(ptr))
        if let error = reply.error { throw EditorError(message: error) }
        guard let result = reply.result else {
            throw EditorError(message: "The requested frame is no longer active.")
        }
        return result
    }

    private static func call<T: Decodable>(
        _ data: Data, limit: Int, as type: T.Type,
        _ invoke: (UnsafePointer<UInt8>, Int) -> UnsafeMutablePointer<CChar>?
    ) throws -> T {
        let reply = try data.withUnsafeBytes { (buffer: UnsafeRawBufferPointer) in
            guard (1...limit).contains(buffer.count),
                let bytes = buffer.bindMemory(to: UInt8.self).baseAddress
            else { throw EditorError(message: "Invalid request size.") }
            return invoke(bytes, buffer.count)
        }
        return try decode(reply, type)
    }

    @MainActor static func start(layer: CAMetalLayer, size: PixelSize) async throws {
        guard retainedLayer == nil,
            let width = UInt32(exactly: size.width), let height = UInt32(exactly: size.height)
        else { throw EditorError(message: "Invalid or duplicate stage.") }
        retainedLayer = layer
        let address = UInt(bitPattern: Unmanaged.passUnretained(layer).toOpaque())
        do {
            try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
                renderer.async {
                    continuation.resume(
                        with: Result {
                            guard let layer = UnsafeMutableRawPointer(bitPattern: address) else {
                                throw EditorError(message: "No Metal layer available.")
                            }
                            _ = try decode(extents_start(layer, width, height), Bool.self)
                        })
                }
            }
        } catch {
            retainedLayer = nil
            throw error
        }
    }

    static func open(_ urls: [URL], recursive: Bool) async throws -> [Photo] {
        guard (1...Int(EXTENTS_IMPORT_COUNT)).contains(urls.count),
            urls.allSatisfy({ url in
                let host = url.host?.lowercased() ?? ""
                return url.isFileURL && (host.isEmpty || host == "localhost")
            })
        else {
            throw EditorError(message: "Select local photos or a folder.")
        }
        return try await withCheckedThrowingContinuation { continuation in
            imports.async {
                continuation.resume(
                    with: Result {
                        let data = try JSONEncoder().encode(urls.map(\.path))
                        return try call(data, limit: Int(EXTENTS_IMPORT_LIMIT), as: [Photo].self) {
                            extents_import($0, $1, recursive)
                        }
                    })
            }
        }
    }

    /// Create this task outside the UI actor. The first edit can reach the
    /// renderer while AppKit refreshes the labels for that same gesture.
    static func draw(_ edit: Edit) -> Task<Bool, Error> {
        Task(priority: .userInitiated) {
            try await send(
                Command(
                    op: .edit, token: edit.token, serial: edit.serial,
                    recipe: edit.recipe), Bool.self)
        }
    }

    static func send<T: Decodable & Sendable>(_ command: Command, _ type: T.Type) async throws -> T {
        try Task.checkCancellation()
        return try await withCheckedThrowingContinuation { continuation in
            let work: @Sendable () -> Void = {
                continuation.resume(
                    with: Result {
                        let data = try JSONEncoder().encode(command)
                        return try call(data, limit: Int(EXTENTS_REQUEST_LIMIT), as: T.self, extents_request)
                    })
            }
            switch command.op {
            case .thumbnail, .metadata: thumbnails.addOperation(work)
            case .select, .save, .annotate, .cacheSize, .clearCache: io.async(execute: work)
            case .develop: development.async(execute: work)
            case .preview: previews.async(execute: work)
            case .scope, .illuminant, .gamut, .checkpoint, .checkpoints, .removeCheckpoint:
                analysis.async(execute: work)
            default: renderer.async(execute: work)
            }
        }
    }
}
