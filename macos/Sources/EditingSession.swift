import AppKit

/// Only one editing session owns a document. UI selection may change faster than
/// disk IO. Coalesce it and keep the previous document until its save succeeds.
@MainActor final class EditingSession {
    let stage: Stage
    private(set) var photo: Photo?
    private(set) var edits: Editing?
    private(set) var balance: SourceBalance?
    private(set) var metadata: Metadata?
    private(set) var developed = false
    private(set) var working = false
    private(set) var saving = false
    private(set) var message = ""
    private(set) var failure: String?
    private var selectionTask: Task<Void, Never>?
    private var desired: Photo?
    private var previewTask: Task<Void, Never>?
    private var developTask: Task<Void, Never>?
    private var saveTimer: Task<Void, Never>?
    private var saveWork: Task<Bool, Never>?
    private var drawWork: Task<Bool, Never>?
    private var balanceWork: Task<Void, Never>?
    private var pendingBalance = false
    private var lastBalance: WhiteBalance?
    var changed: () -> Void = {}
    var recipeChanged: () -> Void = {}
    var saveBlocked: (UInt64) -> Void = { _ in }
    var saved: (Photo) -> Void = { _ in }
    var rendered: () -> Void = {}
    var onFailure: (String) -> Void = { _ in }
    var token: UInt64? { edits?.current.token }
    var canEdit: Bool { developed && !working && stage.ready && stage.active == token }

    // Only run after the current document has drained. An explicit reopen must
    // see changes made externally, even when it resolves to the same library ID.
    var settled: Bool {
        selectionTask == nil && !saving && edits?.pending != true && edits?.dirty != true
    }

    func endDocument() {
        previewTask?.cancel()
        developTask?.cancel()
        balanceWork?.cancel()
        saveTimer?.cancel()
        desired = nil
        balanceWork = nil
        balance = nil
        pendingBalance = false
        lastBalance = nil
        edits = nil
        photo = nil
        metadata = nil
        failure = nil
        message = ""
        developed = false
        stage.beginSelection()
    }
    var highlights = false, shadows = false

    init(_ view: Stage) {
        stage = view
        stage.onError = { [weak self] error in self?.notify(error) }
        stage.sample = { [weak self] owner, point in self?.sample(owner, point) }
    }

    func notify(_ error: Error) {
        failure = error.localizedDescription
        onFailure(error.localizedDescription)
        changed()
    }

    func select(_ next: Photo) {
        desired = next
        guard selectionTask == nil else { return }
        selectionTask = Task {
            defer {
                working = false
                selectionTask = nil
                changed()
            }
            while let chosen = desired {
                desired = nil
                if photo?.id == chosen.id, token != nil, failure == nil || edits?.dirty == true { continue }
                working = true
                stage.cancelPointer()
                edits?.endGesture()
                changed()
                guard await flush() else {
                    if let photo { saveBlocked(photo.id) }
                    desired = nil
                    return
                }
                if desired != nil { continue }
                endDocument()
                photo = chosen
                message = "Opening \(chosen.name)…"
                changed()
                let size = stage.pixelSize
                do {
                    let selection = try await Engine.send(
                        Command(
                            op: .select, id: chosen.id,
                            width: size.width, height: size.height), Selection.self)
                    edits = Editing(selection)
                    photo?.edited = selection.edited
                    if desired?.id == chosen.id { desired = nil }
                    if desired == nil { load(chosen, selection.token) }
                } catch {
                    message = ""
                    if desired == nil { notify(error) }
                }
            }
        }
    }

    /// The confirmation sheet is for one precise draft. A delayed response
    /// may never discard edits made after that sheet opened.
    @discardableResult func discardAndReopen(_ draft: Edit) -> Bool {
        guard let photo, failure != nil, let state = edits, state.current == draft,
            state.dirty || state.pending, !saving, selectionTask == nil, drawWork == nil
        else { return false }
        saveTimer?.cancel()
        working = true
        // Send the previous baseline through the ordinary edit queue. This
        // releases the Rust draft without publishing over the external file.
        edits?.change(state.persisted)
        select(photo)
        return true
    }

    private func load(_ chosen: Photo, _ owner: UInt64) {
        Task {
            let data = try? await Engine.send(Command(op: .metadata, id: chosen.id), Metadata.self)
            guard token == owner else { return }
            metadata = data
            changed()
        }
        previewTask = Task {
            guard let dims = try? await Engine.send(Command(op: .preview, token: owner), [Int].self),
                token == owner, !developed, !Task.isCancelled
            else { return }
            stage.show(owner, dimensions: dims)
            message = "Preview"
            changed()
        }
        developTask = Task {
            do {
                let full = try await Engine.send(Command(op: .develop, token: owner), Development.self)
                guard !Task.isCancelled, token == owner else { return }
                developed = true
                message = full.profileFallback ? "Using fallback color profile" : ""
                stage.show(owner, dimensions: full.dimensions)
                if shadows || highlights { applyClipping() }
                refreshBalance()
                rendered()
                changed()
            } catch {
                guard !Task.isCancelled, token == owner else { return }
                message = ""
                notify(error)
            }
        }
    }

    func adjust(_ field: Adjustment, _ value: Double, grouping: Bool) {
        guard canEdit, var recipe = edits?.current.recipe else { return }
        recipe.adjust(field, to: value, source: balance)
        apply(recipe, grouping: grouping ? field : nil)
    }
    func setWhite(_ mode: Illuminant) {
        guard canEdit, var recipe = edits?.current.recipe, mode != .custom else { return }
        recipe.setBalance(WhiteBalance(mode: mode))
        apply(recipe)
    }
    func reset(_ field: Adjustment) {
        guard canEdit, var recipe = edits?.current.recipe else { return }
        if field.balance {
            recipe.white_balance = nil
            recipe.temperature = 0
            recipe.tint = 0
        } else {
            recipe.adjust(field, to: 0, source: balance)
        }
        apply(recipe)
    }
    func apply(_ recipe: Recipe, grouping: Adjustment? = nil) {
        guard canEdit, recipe != edits?.current.recipe else { return }
        edits?.change(recipe, grouping: grouping)
        edited()
    }
    func endGesture() { edits?.endGesture() }
    func undo() {
        guard canEdit, edits?.canUndo == true else { return }
        edits?.undo()
        edited()
    }
    func redo() {
        guard canEdit, edits?.canRedo == true else { return }
        edits?.redo()
        edited()
    }

    private func edited() {
        failure = nil
        _ = submit()
        recipeChanged()
        saveTimer?.cancel()
        saveTimer = Task {
            do { try await Task.sleep(for: .milliseconds(750)) } catch { return }
            _ = await flush()
        }
    }

    @discardableResult private func submit() -> Task<Bool, Never> {
        if let drawWork { return drawWork }
        guard let initial = edits?.current, edits?.pending == true else { return Task { true } }
        let first = Engine.draw(initial)
        let job = Task<Bool, Never> {
            defer { drawWork = nil }
            var record = initial
            var draw = first
            while true {
                do {
                    _ = try await draw.value
                    guard token == record.token else { return false }
                    edits?.acknowledge(record)
                    if !working, record == edits?.current {
                        if lastBalance != record.recipe.white_balance { refreshBalance() }
                        rendered()
                    }
                } catch {
                    guard token == record.token else { return false }
                    if record == edits?.current {
                        notify(error)
                        return false
                    }
                }
                // Skip any intermediate values authored while the GPU was busy.
                guard edits?.pending == true, let latest = edits?.current else { return true }
                record = latest
                draw = Engine.draw(latest)
            }
        }
        drawWork = job
        return job
    }

    /// Drain before selecting a different photo or quitting. A new edit while a
    /// write is in flight stays dirty even if the older save succeeds.
    @discardableResult func flush() async -> Bool {
        while let edits, edits.pending || edits.dirty || saving {
            if let saveWork {
                if !(await saveWork.value) { return false }
                continue
            }
            if edits.pending {
                if !(await submit().value) { return false }
                continue
            }
            let record = edits.current
            saving = true
            changed()
            let job = Task<Bool, Never> {
                defer {
                    saving = false
                    saveWork = nil
                    changed()
                }
                do {
                    let result = try await Engine.send(
                        Command(
                            op: .save, token: record.token,
                            serial: record.serial), Saved.self)
                    guard token == record.token else { return false }
                    self.edits?.confirm(record)
                    photo?.edited = result.edited
                    if let photo { saved(photo) }
                    failure = nil
                    return true
                } catch {
                    guard token == record.token else { return false }
                    // The draw queue may have already accepted a newer edit.
                    // Retry the newest snapshot. A real disk conflict still
                    // fails its revision check, without overwriting that file.
                    if self.edits?.current != record { return true }
                    notify(error)
                    return false
                }
            }
            saveWork = job
            if !(await job.value) { return false }
        }
        return true
    }

    func finish() async -> Bool {
        saveTimer?.cancel()
        if let selectionTask { await selectionTask.value }
        return await flush()
    }

    private func refreshBalance() {
        pendingBalance = true
        guard balanceWork == nil else { return }
        balanceWork = Task {
            defer { if !Task.isCancelled { balanceWork = nil } }
            while pendingBalance, let record = edits?.current, !Task.isCancelled {
                pendingBalance = false
                let next = try? await Engine.send(
                    Command(op: .illuminant, token: record.token), SourceBalance.self)
                guard !Task.isCancelled, token == record.token else { return }
                if record.recipe.white_balance == edits?.current.recipe.white_balance {
                    balance = next
                    lastBalance = record.recipe.white_balance
                    changed()
                }
            }
        }
    }

    func applyClipping() {
        guard let token, developed else { return }
        Task {
            do {
                _ = try await Engine.send(
                    Command(
                        op: .clipping, token: token,
                        shadows: shadows, highlights: highlights), Bool.self)
            } catch  where token == self.token { notify(error) } catch {}
        }
    }
    private func sample(_ owner: UInt64, _ point: CGPoint) {
        guard canEdit, let record = edits?.current, record.token == owner else { return }
        stage.picking = false
        Task {
            guard await submit().value, edits?.current == record else { return }
            do {
                let sample = try await Engine.send(
                    Command(
                        op: .sample, token: owner, serial: record.serial,
                        x: point.x, y: point.y), WhiteBalance.self)
                guard edits?.current == record, canEdit else { return }
                var recipe = record.recipe
                recipe.setBalance(sample)
                apply(recipe)
            } catch  where edits?.current == record { notify(error) } catch {}
        }
    }
}
