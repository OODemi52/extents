import AppKit
import os

/// Opt in once at launch. Only these enums, a process-local sequence and
/// monotonic durations can reach the buffer. No log messages or payloads.
enum LocalDiagnostics {
    static let enabled = getenv("EXTENTS_LOCAL_DIAGNOSTICS").map { strcmp($0, "1") == 0 } ?? false
    static let capacity = 128

    enum Operation: String, Sendable {
        case `import`, select, preview, develop, save
    }

    enum Outcome: String, Sendable {
        case ok, rejected, cancelled, encode, decode, mismatch
        case rustFailed, invalidRequest, io, sidecar, internalFailure

        init(rust: UInt8) {
            switch Int32(rust) {
            case EXTENTS_OK: self = .ok
            case EXTENTS_INVALID: self = .invalidRequest
            case EXTENTS_IO: self = .io
            case EXTENTS_SIDECAR: self = .sidecar
            case EXTENTS_INTERNAL: self = .internalFailure
            default: self = .rustFailed
            }
        }
    }

    struct Entry: Sendable {
        let sequence: UInt64
        let operation: Operation
        let outcome: Outcome
        let queueNS: UInt64
        let rustNS: UInt64?
        let totalNS: UInt64
    }

    private struct Buffer {
        var next: UInt64 = 0
        var entries = [Entry]()
        var oldest = 0

        init() { entries.reserveCapacity(capacity) }

        mutating func append(_ entry: Entry) {
            if entries.count < capacity {
                entries.append(entry)
            } else {
                entries[oldest] = entry
                oldest = (oldest + 1) % capacity
            }
        }
    }

    private static let buffer = OSAllocatedUnfairLock(initialState: Buffer())

    struct Call: Sendable {
        let sequence: UInt64
        let operation: Operation
        private let start: UInt64
        var elapsed: UInt64 { DispatchTime.now().uptimeNanoseconds &- start }

        init?(_ operation: Operation) {
            guard enabled else { return nil }
            self.operation = operation
            start = DispatchTime.now().uptimeNanoseconds
            sequence = buffer.withLock {
                $0.next = $0.next == .max ? 1 : $0.next + 1
                return $0.next
            }
        }

        static func begin(_ op: OperationName) -> Call? {
            switch op {
            case .select: Call(.select)
            case .preview: Call(.preview)
            case .develop: Call(.develop)
            case .save: Call(.save)
            default: nil
            }
        }

        func finish(_ outcome: Outcome, queueNS: UInt64 = 0, rustNS: UInt64? = nil) {
            let entry = Entry(
                sequence: sequence, operation: operation, outcome: outcome,
                queueNS: queueNS, rustNS: rustNS, totalNS: elapsed)
            buffer.withLock { $0.append(entry) }
        }
    }

    // Format a single snapshot outside the lock. No subscriptions or polling.
    static func snapshot() -> [Entry] {
        guard enabled else { return [] }
        return buffer.withLock { state in
            Array(state.entries[state.oldest...] + state.entries[..<state.oldest])
        }
    }

    static func text() -> String {
        snapshot().reversed().map { row in
            let rust = row.rustNS.map { String($0 / 1_000) } ?? "–"
            return "#\(row.sequence)  \(row.operation.rawValue)  \(row.outcome.rawValue)"
                + "    queue \(row.queueNS / 1_000)    Rust \(rust)    total \(row.totalNS / 1_000)"
        }.joined(separator: "\n")
    }

    @MainActor static func inspect(in window: NSWindow?) {
        guard enabled, let window, window.attachedSheet == nil else { return }
        let alert = NSAlert()
        alert.messageText = "Local diagnostics"
        alert.informativeText = "Latest \(capacity) completed calls, newest first. Times in microseconds."
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 620, height: 300))
        scroll.hasVerticalScroller = true
        let view = NSTextView(frame: scroll.contentView.bounds)
        view.isEditable = false
        view.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        let rows = text()
        view.string = rows.isEmpty ? "No completed calls." : rows
        scroll.documentView = view
        alert.accessoryView = scroll
        alert.beginSheetModal(for: window)
    }
}
