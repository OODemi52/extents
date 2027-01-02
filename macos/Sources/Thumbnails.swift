import AppKit

@MainActor final class Thumbnails {
    private let cache = NSCache<NSString, NSImage>()
    private var inFlight = Set<String>()
    private var failed = Set<String>()
    private var generation = 0
    var changed: (UInt64) -> Void = { _ in }
    init() {
        cache.countLimit = 320
        cache.totalCostLimit = 96 * 1024 * 1024
    }
    func clear() {
        cache.removeAllObjects()
        failed.removeAll()
        generation += 1
    }
    func image(_ photo: Photo) -> NSImage? {
        let key = "\(photo.id)-\(photo.modified)-\(photo.size)-\(generation)"
        if let image = cache.object(forKey: key as NSString) { return image }
        guard !failed.contains(key), inFlight.count < 8, inFlight.insert(key).inserted else { return nil }
        let ticket = generation
        Task {
            defer {
                inFlight.remove(key)
                changed(photo.id)
            }
            do {
                let filename = try await Engine.send(Command(op: .thumbnail, id: photo.id), String.self)
                let thumb = await Task.detached(priority: .userInitiated) { () -> CGImage? in
                    guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: filename) as CFURL, nil)
                    else { return nil }
                    let options: [CFString: Any] = [
                        kCGImageSourceShouldCacheImmediately: true,
                        kCGImageSourceCreateThumbnailFromImageAlways: true,
                        kCGImageSourceCreateThumbnailWithTransform: true,
                        kCGImageSourceThumbnailMaxPixelSize: 640,
                    ]
                    return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
                }.value
                guard ticket == generation else { return }
                guard let thumb else {
                    failed.insert(key)
                    return
                }
                let image = NSImage(cgImage: thumb, size: NSSize(width: thumb.width, height: thumb.height))
                cache.setObject(image, forKey: key as NSString, cost: thumb.bytesPerRow * thumb.height)
            } catch {
                if ticket == generation { failed.insert(key) }
            }
        }
        return nil
    }
}
