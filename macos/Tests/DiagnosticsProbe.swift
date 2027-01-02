import AppKit

/// Paired runs use the same optimized executable, each in a new temporary home.
/// Timings end at the engine reply or editor readiness, before display delivery.
extension WindowChecks {
    private func usage() throws -> rusage_info_v4 {
        var info = rusage_info_v4()
        let result = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) {
                proc_pid_rusage(getpid(), RUSAGE_INFO_V4, $0)
            }
        }
        try require(result == 0, "Process counters unavailable.")
        return info
    }

    func checkDiagnostics(home: URL) async throws {
        typealias D = LocalDiagnostics
        let mode = getenv("EXTENTS_LOCAL_DIAGNOSTICS").map { String(cString: $0) }
        try require(mode == (D.enabled ? "1" : "0"), "Pass an explicit diagnostic mode.")
        try require(URL(fileURLWithPath: NSHomeDirectory()).resolvingSymlinksInPath().path == home.path,
                    "Expected an isolated test profile.")
        let files = home.appendingPathComponent("fixtures", isDirectory: true)
        try FileManager.default.createDirectory(at: files, withIntermediateDirectories: false)
        let urls = (0..<12).map { files.appendingPathComponent("private-canary-\($0).png") }
        let originals = try urls.enumerated().map { try fixture($1, seed: UInt8($0 * 17)) }
        let editor = Application()
        let window = editor.makeEditorWindow()
        window.ignoresMouseEvents = true
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        await editor.workspace.start()
        try require(editor.workspace.engineReady, "Engine startup failed.")
        let menu = NSApp.mainMenu?.items.first?.submenu?.item(withTitle: "Local Diagnostics…")
        try require((menu != nil) == D.enabled, "Unexpected diagnostic command.")
        let size = editor.workspace.session.stage.pixelSize
        var samples = [String: [UInt64]]()
        func time<T: Sendable>(_ name: String, _ run: () async throws -> T) async rethrows -> T {
            let start = DispatchTime.now().uptimeNanoseconds
            let value = try await run()
            samples[name, default: []].append(DispatchTime.now().uptimeNanoseconds - start)
            return value
        }

        let start = try usage()
        let photos = try await time("import") { try await Engine.open([files], recursive: false) }
        try require(photos.count == urls.count, "Expected all fixtures.")
        for photo in photos {
            _ = try await time("thumbnail") {
                try await Engine.send(Command(op: .thumbnail, id: photo.id), String.self)
            }
        }
        var token: UInt64 = 0
        for photo in photos {
            let selection = try await time("select") {
                try await Engine.send(
                    Command(op: .select, id: photo.id, width: size.width, height: size.height), Selection.self)
            }
            token = selection.token
            _ = try await time("preview") {
                try await Engine.send(Command(op: .preview, token: token), [Int].self)
            }
            _ = try await time("develop") {
                try await Engine.send(Command(op: .develop, token: token), Development.self)
            }
        }
        let beforeDrag = D.snapshot().count
        for n in 1...60 {
            var recipe = Recipe()
            recipe.exposure_ev = Double(n) / 100
            _ = try await time("adjust") {
                try await Engine.draw(Edit(token: token, serial: UInt64(n), recipe: recipe)).value
            }
        }
        try require(beforeDrag == D.snapshot().count, "Unexpected slider events.")
        let saved = try await time("save") {
            try await Engine.send(Command(op: .save, token: token, serial: 60), Saved.self)
        }
        try require(!saved.dirty && saved.edited, "Edit did not reach disk.")
        guard let last = photos.last else { throw EditorError(message: "No selection.") }
        let active = last.url.appendingPathExtension("exts")
        let prior = try Data(contentsOf: active)
        let end = try usage()

        // Let outstanding draws settle before measuring the idle interval.
        try await Task.sleep(for: .milliseconds(300))
        let idle = try usage()
        let cpu = clock()
        try await Task.sleep(for: .seconds(1))
        let cpuMS = Double(clock() - cpu) * 1000 / Double(CLOCKS_PER_SEC)
        let rested = try usage()
        let rows = D.snapshot()
        if D.enabled {
            try require(rows.count == 2 + 3 * photos.count && rows.first?.operation == .import
                && rows.last?.operation == .save, "Unexpected operation count.")
            try require(rows.enumerated().allSatisfy { i, row in
                guard let rustNS = row.rustNS else { return false }
                return row.sequence == UInt64(i + 1) && row.outcome == .ok
                    && row.totalNS >= row.queueNS + rustNS
            }, "Unmatched timing or receipt.")
        } else {
            try require(rows.isEmpty, "Disabled diagnostics retained events.")
        }
        print("diagnostics=\(D.enabled) rows=\(rows.count) stride=\(MemoryLayout<D.Entry>.stride)")
        print("peak_bytes=\(end.ri_lifetime_max_phys_footprint) footprint_bytes=\(rested.ri_phys_footprint)"
            + " writes=\(end.ri_logical_writes - start.ri_logical_writes)"
            + " idle_writes=\(rested.ri_logical_writes - idle.ri_logical_writes) idle_cpu_ms=\(cpuMS)")

        // A folder with a sensitive-looking name, a stale request and a real
        // conflicting writer must leave no payload or free-form message behind.
        let outside = Data("private-canary-external".utf8)
        try outside.write(to: active)
        var changed = Recipe()
        changed.exposure_ev = -1
        _ = try await Engine.draw(Edit(token: token, serial: 61, recipe: changed)).value
        let conflict = try? await Engine.send(Command(op: .save, token: token, serial: 61), Saved.self)
        try require(conflict == nil && prior != outside, "Expected a failed save.")
        try require(try Data(contentsOf: active) == outside, "Overwrote another writer.")
        let stale = try? await Engine.send(Command(op: .develop, token: UInt64.max), Development.self)
        let missing = try? await Engine.open([files.appendingPathComponent("private-canary-missing")], recursive: false)
        let invalid = try? await Engine.open([], recursive: false)
        try require(stale == nil && missing == nil && invalid == nil, "Expected failed operations.")
        if D.enabled {
            let failed = D.snapshot().suffix(4)
            try require(failed.map(\.outcome) == [.sidecar, .rustFailed, .io, .rejected], "Incorrect failure codes.")
            let text = D.text()
            try require(!text.contains("private-canary") && !text.contains(home.path)
                && !text.contains(String(UInt64.max)) && !text.contains("selection has changed"), "Diagnostic disclosure.")
        } else {
            try require(D.text().isEmpty, "Unexpected failure records.")
        }
        try prior.write(to: active)
        let retry = try await Engine.send(Command(op: .save, token: token, serial: 61), Saved.self)
        try require(!retry.dirty && retry.edited, "Save retry failed.")

        // Check bounded rollover on a read-only path with no image or cache work.
        let before = try usage()
        let begin = DispatchTime.now().uptimeNanoseconds
        for _ in 0..<(D.capacity * 4) {
            let result = try? await Engine.send(Command(op: .develop, token: UInt64.max), Development.self)
            try require(result == nil, "Stale request succeeded.")
        }
        let perCall = (DispatchTime.now().uptimeNanoseconds - begin) / UInt64(D.capacity * 4)
        let after = try usage()
        let recent = D.snapshot()
        try require(recent.count == (D.enabled ? D.capacity : 0)
            && recent.allSatisfy { $0.operation == .develop && $0.outcome == .rustFailed }, "Unexpected rollover.")
        print("stale_calls=\(D.capacity * 4) retained=\(recent.count) mean_ns=\(perCall)"
            + " stale_writes=\(after.ri_logical_writes - before.ri_logical_writes)")

        let w = editor.workspace
        w.setDetail(false)
        // Drop only the editor's in-memory thumbnails between warm disk reads.
        for pass in 0...7 {
            w.thumbs.clear()
            try await time(pass == 0 ? "first_grid" : "grid") {
                w.library.open([files], recursive: false)
                try await wait(for: "grid", interval: .milliseconds(1)) {
                    guard !w.library.opening, w.library.visible.count == urls.count else { return false }
                    return w.library.visible.compactMap { w.thumbs.image($0) }.count == urls.count
                }
            }
        }
        w.setDetail(true)
        try await wait(for: "first photo") { w.session.canEdit && w.session.photo?.id == w.library.current?.id }
        for index in 1..<w.library.visible.count {
            let expected = w.library.visible[index].id
            try await time("switch") {
                w.library.select(index)
                try await wait(for: "editable photo", interval: .milliseconds(1)) {
                    w.session.canEdit && w.session.photo?.id == expected
                }
            }
        }
        for (name, values) in samples.sorted(by: { $0.key < $1.key }) {
            let ordered = values.sorted()
            let median = (ordered[(values.count - 1) / 2] + ordered[values.count / 2]) / 2
            print("\(name) count=\(values.count) median_us=\(median / 1000)")
        }
        if D.enabled {
            guard let menu, let owner = menu.menu else { throw EditorError(message: "Missing inspection menu.") }
            owner.performActionForItem(at: owner.index(of: menu))
            guard let sheet = window.attachedSheet else { throw EditorError(message: "No diagnostic sheet.") }
            window.endSheet(sheet)
        }
        for (url, original) in zip(urls, originals) {
            try require(try Data(contentsOf: url) == original, "Modified a fixture.")
        }
        print("PASS synthetic diagnostics, conflict retry, redaction, warm grid, switching and originals")
    }
}
