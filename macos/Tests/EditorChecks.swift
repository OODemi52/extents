import CoreGraphics
import Foundation

/// Exercise the same value types as the real window. No app, GPU or user files.
@main enum EditorChecks {
    @MainActor static func main() async {
        sliders()
        ownership()
        gestures()
        scopes()
        await libraryWrites()
        diagnostics()
        print("Passed ten slider mappings, late receipts, gestures, scopes and pending library writes.")
    }

    static func diagnostics() {
        typealias D = LocalDiagnostics
        precondition(D.enabled)
        for op: OperationName in [.view, .edit, .thumbnail, .metadata, .clipping, .scope, .gamut] {
            precondition(D.Call.begin(op) == nil)
        }
        precondition(D.snapshot().isEmpty)
        let first = D.Call(.import)!
        let second = D.Call.begin(.save)!
        second.finish(.sidecar)
        first.finish(.io)
        precondition(D.snapshot().map(\.sequence) == [2, 1])
        precondition(D.Outcome(rust: 255) == .rustFailed)
        DispatchQueue.concurrentPerform(iterations: D.capacity * 4) { _ in
            D.Call.begin(.preview)!.finish(.ok)
        }
        let concurrent = D.snapshot()
        precondition(concurrent.count == D.capacity && Set(concurrent.map(\.sequence)).count == D.capacity)
        for _ in 0...D.capacity { D.Call.begin(.develop)!.finish(.ok) }
        let newest = D.snapshot()
        precondition(newest.count == D.capacity && newest.allSatisfy { $0.operation == .develop })
        precondition(newest.last!.sequence - newest.first!.sequence == UInt64(D.capacity - 1))
        precondition(D.text().hasPrefix("#\(newest.last!.sequence)  develop  ok"))
        print("PASS diagnostics allowlist, concurrent IDs, completion order and bounded eviction")
    }

    @MainActor static func libraryWrites() async {
        let queue = LibraryWrites()
        var events = [Int]()
        queue.enqueue {
            events.append(1)
            await Task.yield()
            events.append(2)
            return false
        }
        queue.enqueue {
            events.append(3)
            return true
        }
        precondition(queue.pending && events.isEmpty)
        let firstBatch = await queue.drain()
        precondition(!firstBatch && !queue.pending && events == [1, 2, 3])
        queue.enqueue {
            queue.enqueue {
                events.append(5)
                return true
            }
            events.append(4)
            return true
        }
        let secondBatch = await queue.drain()
        precondition(secondBatch && !queue.pending && events == [1, 2, 3, 4, 5])
    }

    static func sliders() {
        let source = SourceBalance(
            mode: .asShot, kelvin: 5300, tint: -4,
            asShotKelvin: 5300, asShotTint: -4, cameraCalibrated: true)
        for field in Adjustment.allCases {
            var previous = -Double.infinity
            for i in 0...200 {
                let value = field.value(at: Double(i) / 200)
                precondition(value >= previous && field.limits.contains(value))
                precondition(field.value(at: field.fraction(value)) == value)
                var recipe = Recipe()
                recipe.adjust(field, to: value, source: source)
                precondition(recipe.value(field, source) == value)
                for other in Adjustment.allCases where other != field {
                    precondition(recipe.value(other, source) == Recipe().value(other, source))
                }
                previous = value
            }
            precondition(field.value(at: -1) == field.limits.lowerBound)
            precondition(field.value(at: 2) == field.limits.upperBound)
        }
    }

    static func ownership() {
        var state = Editing(Selection(token: 1, recipe: .init(), legacy: nil, edited: false))
        var draft = Recipe()
        draft.exposure_ev = 0.25
        state.change(draft, grouping: .exposure)
        let first = state.current
        draft.exposure_ev = 1
        state.change(draft, grouping: .exposure)
        let latest = state.current
        state.acknowledge(first)
        state.confirm(first)
        precondition(state.pending && state.dirty && state.current == latest)
        state.acknowledge(latest)
        state.confirm(latest)
        state.confirm(first)
        state.confirm(Edit(token: 99, serial: latest.serial, recipe: .init()))
        precondition(!state.dirty && !state.pending && state.persisted == draft)
        state.undo()
        precondition(state.current.recipe == Recipe() && !state.canUndo)
        state.redo()
        precondition(state.current.recipe == draft && !state.dirty && state.pending)
    }

    static func scopes() {
        let plane = Scope(kind: .waveform, binWidth: 2, binHeight: 1, counts: [9, 0, 0, 9, 0, 3, 1, 2])
        let parade = ScopeImage.render(plane, mode: .parade, luma: true)!
        let data = parade.dataProvider!.data!
        let bytes = Array(UnsafeBufferPointer(start: CFDataGetBytePtr(data), count: CFDataGetLength(data)))
        precondition(parade.width == 6 && bytes.count == 24)
        precondition(bytes[0] == 255 && bytes[1] == 0 && bytes[13] == 255 && bytes[22] > 0)
        let mono = ScopeImage.render(plane, mode: .density(.waveform), luma: true)!
        let grayData = mono.dataProvider!.data!
        let gray = Array(UnsafeBufferPointer(start: CFDataGetBytePtr(grayData), count: CFDataGetLength(grayData)))
        precondition(gray[0] == gray[1] && gray[1] == gray[2] && gray[4] > gray[0])
        precondition(ScopeImage.render(plane, mode: .density(.vectorscope), luma: false) == nil)
        precondition(CubeCamera.axis(0.25) == 0.25 && CubeCamera.axis(-1) < 0 && CubeCamera.axis(2) > 1)
        let cloud = GamutSamples(samples: [[0.1, 0.8, -0.01, 1, 0.3, 0.6, 1]])
        var camera = CubeCamera()
        let side = camera.draw(cloud)!
        camera.orbit(dx: 37, dy: 14)
        let turn = camera.draw(cloud)!
        precondition((side.dataProvider!.data! as Data) != (turn.dataProvider!.data! as Data))
        camera.output = true
        let monitor = camera.draw(cloud)!
        precondition((turn.dataProvider!.data! as Data) != (monitor.dataProvider!.data! as Data))
    }

    static func gestures() {
        let photo = PixelSize(1280, 800)
        let narrow = PixelSize(700, 588)
        let wide = PixelSize(944, 588)
        var camera = Camera(photo: photo)
        let manual = Placement(basis: narrow, zoom: 3)
        camera.set(manual)
        camera.begin(.zero)
        camera.drag(CGPoint(x: 10000, y: 0), size: narrow)
        let edge = camera.state.x
        camera.drag(CGPoint(x: 9992, y: 0), size: narrow)
        precondition(abs((camera.state.x - edge) * narrow.w / 2 + 6) < 0.001)
        camera.set(.fit)
        camera.drag(CGPoint(x: 100, y: 0), size: narrow)
        precondition(!camera.release() && camera.state.fitted)
        let size = camera.state.displayed(in: wide, photo: photo)
        precondition(abs(size.zoom * wide.fit(photo) * photo.w - 912.576) < 0.001)
        let wheel = manual.magnified(by: 1.1, anchor: .zero, in: narrow, photo: photo)
        let moved = wheel.displayed(in: wide, photo: photo)
        precondition(abs(moved.zoom * wide.fit(photo) * photo.w - 2310) < 0.001)
    }
}
