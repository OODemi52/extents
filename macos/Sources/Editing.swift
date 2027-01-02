import Foundation

struct Edit: Sendable, Equatable {
    let token, serial: UInt64
    let recipe: Recipe
}

/// A drag may generate many more values than the GPU can draw. Keep at most
/// one in flight and one pending full recipe. History records one gesture.
struct Editing {
    private(set) var current: Edit
    private(set) var persisted: Recipe
    private(set) var submitted: UInt64 = 0
    private var undoStack = [Recipe](), redoStack = [Recipe]()
    private var gesture: Adjustment?
    var legacy: Double?
    var dirty: Bool { current.recipe != persisted }
    var pending: Bool { current.serial != submitted }
    var canUndo: Bool { !undoStack.isEmpty }
    var canRedo: Bool { !redoStack.isEmpty }

    init(_ selection: Selection) {
        current = Edit(token: selection.token, serial: 0, recipe: selection.recipe)
        persisted = selection.recipe
        legacy = selection.legacy
    }

    mutating func change(_ recipe: Recipe, grouping field: Adjustment? = nil) {
        guard recipe != current.recipe else { return }
        if field == nil || gesture != field {
            undoStack.append(current.recipe)
            if undoStack.count > 120 { undoStack.removeFirst() }
        }
        gesture = field
        redoStack.removeAll(keepingCapacity: true)
        advance(recipe)
    }
    mutating func endGesture() { gesture = nil }
    mutating func undo() {
        guard let older = undoStack.popLast() else { return }
        gesture = nil
        redoStack.append(current.recipe)
        advance(older)
    }
    mutating func redo() {
        guard let newer = redoStack.popLast() else { return }
        gesture = nil
        undoStack.append(current.recipe)
        advance(newer)
    }
    private mutating func advance(_ recipe: Recipe) {
        current = Edit(token: current.token, serial: current.serial + 1, recipe: recipe)
    }
    mutating func acknowledge(_ record: Edit) {
        guard current.token == record.token, record.serial <= current.serial else { return }
        submitted = max(submitted, record.serial)
    }
    private var savedThrough: UInt64 = 0
    mutating func confirm(_ record: Edit) {
        guard current.token == record.token, record.serial <= submitted, record.serial >= savedThrough else {
            return
        }
        persisted = record.recipe
        savedThrough = record.serial
        legacy = nil
    }
}
