import Foundation

/// Register work synchronously, before a key repeat or Quit can reach the
/// event loop. Keep ratings, flags, checkpoints and their UI updates in
/// click order, even if a previous write failed.
@MainActor final class LibraryWrites {
    private var last: Task<Bool, Never>?
    private var count = 0
    var pending: Bool { last != nil }

    func enqueue(_ write: @escaping @MainActor () async -> Bool) {
        let previous = last
        count += 1
        last = Task {
            let priorSuccess = await previous?.value ?? true
            let success = await write()
            count -= 1
            if count == 0 { last = nil }
            return priorSuccess && success
        }
    }

    func drain() async -> Bool {
        var success = true
        while let task = last {
            if !(await task.value) { success = false }
        }
        return success
    }
}
