import AppKit

extension Application {
    func installCommands() {
        let w = workspace
        let session = w.session
        let stage = session.stage
        let library = w.library
        w.header.filter.run = { [weak self] in self?.filters() }
        w.header.warning.run = { [weak self] in self?.explainSaveFailure() }
        w.footer.zoom.run = { [weak self] in self?.zoomMenu().pop(under: w.footer.zoom) }
        w.footer.sort.run = { [weak self] in self?.sortMenu() }
        w.footer.rating.run = { [weak self] in self?.photoMenu().pop(under: w.footer.rating) }
        w.grid.menuForPhoto = { [weak self] in self?.photoMenu() ?? NSMenu() }
        w.strip.menuForPhoto = w.grid.menuForPhoto
        w.inspector.showOptions = { [weak self] button in self?.actions().pop(under: button) }
        w.sidebar.settings.run = { [weak self] in self?.settings() }
        w.info.reveal.run = { [weak self] in self?.reveal() }
        w.info.checkpoint.run = { [weak self] in self?.checkpoints() }
        let bar = NSMenu()
        func group(_ name: String) -> NSMenu {
            let root = NSMenuItem()
            let menu = NSMenu(title: name)
            bar.addItem(root)
            root.submenu = menu
            return menu
        }
        let application = group("Extents AppKit")
        application.entry("About Extents AppKit") { NSApp.orderFrontStandardAboutPanel(nil) }
        application.entry("Settings…", key: ",") { [weak self] in self?.settings() }
        if LocalDiagnostics.enabled {
            application.entry("Local Diagnostics…") { [weak w] in LocalDiagnostics.inspect(in: w?.window) }
        }
        application.addItem(.separator())
        application.addItem(
            withTitle: "Hide Extents", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        application.addItem(
            withTitle: "Quit Extents", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let file = group("File")
        file.entry("Open Photos or Folder…", key: "o") { [weak self] in self?.choose() }
        file.entry("Rescan", key: "r") { if !library.roots.isEmpty { w.load(library.roots) } }
        file.entry("Show in Finder", key: "r", modifiers: [.command, .shift]) { [weak self] in self?.reveal() }
        file.addItem(.separator())
        file.entry("Save Edits", key: "s") { [weak self] in
            w.window?.makeFirstResponder(nil)
            Task {
                let saved = await library.writes.drain()
                if !(await session.flush()) {
                    self?.explainSaveFailure()
                } else if saved {
                    w.note("All edits saved")
                }
            }
        }
        file.entry("Inspection Checkpoints…", key: "k") { [weak self] in self?.checkpoints() }
        file.addItem(withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        let edit = group("Edit")
        edit.entry("Undo", key: "z") { [weak self] in self?.undo(false) }
        edit.entry("Redo", key: "z", modifiers: [.command, .shift]) { [weak self] in self?.undo(true) }
        edit.addItem(.separator())
        for (name, action, key) in [
            ("Cut", #selector(NSText.cut(_:)), "x"), ("Copy", #selector(NSText.copy(_:)), "c"),
            ("Paste", #selector(NSText.paste(_:)), "v"),
        ] {
            edit.addItem(withTitle: name, action: action, keyEquivalent: key)
        }
        edit.entry("Select All", key: "a") {
            if let text = NSApp.keyWindow?.firstResponder as? NSText {
                text.selectAll(nil)
            } else {
                library.selectAll()
            }
        }
        edit.entry("Search", key: "f") { w.window?.makeFirstResponder(w.header.search) }
        edit.addItem(.separator())
        edit.entry("Reset Adjustments") { session.apply(Recipe()) }
        let view = group("View")
        view.entry("Grid") { w.setDetail(false) }
        view.entry("Detail") { w.setDetail(true) }
        view.addItem(.separator())
        view.entry("Fit", key: "0") { stage.reset() }
        view.entry("Actual Size", key: "1") { stage.setScale(1) }
        view.entry("Zoom In", key: "=") { stage.zoom(1.1) }
        view.entry("Zoom Out", key: "-") { stage.zoom(1 / 1.1) }
        view.addItem(.separator())
        view.entry("Toggle Library") { w.toggleLibrary() }
        view.entry("Toggle Adjustments") { w.toggle(.adjustments) }
        view.entry("Toggle Info") { w.toggle(.info) }
        view.entry("Toggle Side Panels") { w.togglePanels() }
        view.entry("Toggle Filmstrip") { w.toggleStrip() }
        let photo = group("Photo")
        for (name, flag) in [("Pick", "picked"), ("Reject", "rejected"), ("Unflag", "unflagged")] {
            photo.entry(name) { library.annotate(flag: flag) }
        }
        photo.addItem(.separator())
        for i in 0...5 {
            photo.entry(i == 0 ? "Remove Rating" : String(repeating: "★", count: i)) {
                library.annotate(rating: i)
            }
        }
        let windowMenu = group("Window")
        windowMenu.addItem(
            withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        windowMenu.addItem(withTitle: "Zoom", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
        windowMenu.addItem(
            withTitle: "Enter Full Screen", action: #selector(NSWindow.toggleFullScreen(_:)),
            keyEquivalent: "f"
        ).keyEquivalentModifierMask = [.command, .control]
        NSApp.windowsMenu = windowMenu
        NSApp.mainMenu = bar
    }

    private func undo(_ redo: Bool) {
        if let text = NSApp.keyWindow?.firstResponder as? NSTextView {
            if redo { text.undoManager?.redo() } else { text.undoManager?.undo() }
        } else if redo {
            workspace.session.redo()
        } else {
            workspace.session.undo()
        }
    }

    func handleKey(_ key: NSEvent) -> Bool {
        let w = workspace
        let session = w.session
        let library = w.library
        let flags = key.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if flags.contains(.control) && key.charactersIgnoringModifiers == "0" {
            session.stage.reset()
            return true
        }
        if !flags.intersection([.command, .option, .control]).isEmpty { return false }
        let extend = flags.contains(.shift)
        switch key.keyCode {
        case 123: library.advance(-1, extend: extend)
        case 124: library.advance(1, extend: extend)
        case 125: library.advance(w.detail ? 1 : w.grid.columns, extend: extend)
        case 126: library.advance(w.detail ? -1 : -w.grid.columns, extend: extend)
        case 115: library.select(0, extend: extend)
        case 119: library.select(library.visible.count - 1, extend: extend)
        case 48 where !extend: w.togglePanels()
        case 36: w.setDetail(true)
        case 53:
            if session.stage.picking {
                w.cancelPicker()
            } else if w.library.filter.active {
                w.clearFilter()
            } else {
                w.setDetail(false)
            }
        case 49: if w.detail { session.stage.toggle() } else { w.setDetail(true) }
        default:
            guard let k = key.charactersIgnoringModifiers?.lowercased() else { return false }
            switch k {
            case "g": w.setDetail(false)
            case "d": w.setDetail(true)
            case "e": w.toggle(.adjustments)
            case "i": w.toggle(.info)
            case "f": w.toggleStrip()
            case "l": w.toggleLibrary()
            case "p": library.annotate(flag: "picked")
            case "x": library.annotate(flag: "rejected")
            case "u": library.annotate(flag: "unflagged")
            case "w" where session.canEdit: w.inspector.adjustments.picker.run?()
            case "j":
                session.shadows = !session.shadows
                session.highlights = session.shadows
                w.inspector.low.active = session.shadows
                w.inspector.high.active = session.highlights
                session.applyClipping()
            case "=", "+":
                if w.detail { session.stage.zoom(1.1) } else { w.grid.scale = min(320, w.grid.scale + 20) }
            case "-":
                if w.detail { session.stage.zoom(1 / 1.1) } else { w.grid.scale = max(100, w.grid.scale - 20) }
            default:
                guard let rating = Int(k), (0...5).contains(rating) else { return false }
                library.annotate(rating: rating)
            }
        }
        return true
    }
    private func reveal() {
        let urls = workspace.library.visible.filter { workspace.library.selected.contains($0.id) }.map(\.url)
        if !urls.isEmpty { NSWorkspace.shared.activateFileViewerSelecting(urls) }
    }
    private func filters() {
        let menu = NSMenu()
        let library = workspace.library
        let filter = library.filter
        menu.entry("Clear Filters") { [weak self] in self?.workspace.clearFilter() }
        menu.addItem(.separator())
        menu.entry("Edited Only", checked: filter.editedOnly) {
            library.filter.editedOnly.toggle()
            library.refresh()
        }
        for (text, key) in [("Picked", "picked"), ("Rejected", "rejected"), ("Unflagged", "unflagged")] {
            menu.entry(text, checked: filter.flag == key) {
                library.filter.flag = filter.flag == key ? nil : key
                library.refresh()
            }
        }
        menu.addItem(.separator())
        for n in 0...5 {
            menu.entry(
                n == 0 ? "Any rating" : String(repeating: "★", count: n) + " and up", checked: filter.minimum == n
            ) {
                library.filter.minimum = n
                library.refresh()
            }
        }
        menu.pop(under: workspace.header.filter)
    }
    private func photoMenu() -> NSMenu {
        let menu = NSMenu()
        let library = workspace.library
        for (text, key) in [("Pick", "picked"), ("Reject", "rejected"), ("Unflag", "unflagged")] {
            menu.entry(text, checked: library.current?.flag == key) { library.annotate(flag: key) }
        }
        menu.addItem(.separator())
        for n in 0...5 {
            menu.entry(
                n == 0 ? "Remove Rating" : String(repeating: "★", count: n),
                checked: library.current?.rating == n
            ) { library.annotate(rating: n) }
        }
        menu.addItem(.separator())
        menu.entry("Open in Detail") { [weak self] in self?.workspace.setDetail(true) }
        menu.entry("Show in Finder") { [weak self] in self?.reveal() }
        return menu
    }
    private func zoomMenu() -> NSMenu {
        let menu = NSMenu()
        let stage = workspace.session.stage
        menu.entry("Fit", checked: stage.camera.state.fitted) { stage.reset() }
        for factor in [0.25, 0.5, 1, 2, 3, 4] { menu.entry("\(Int(factor*100))%") { stage.setScale(factor) } }
        return menu
    }
    private func actions() -> NSMenu {
        let menu = NSMenu()
        let session = workspace.session
        menu.autoenablesItems = false
        menu.entry("Capture Checkpoint…", enabled: session.canEdit) { [weak self] in self?.checkpoints() }
        menu.addItem(.separator())
        menu.entry("Reset Adjustments", enabled: session.canEdit) { session.apply(Recipe()) }
        menu.entry("Reopen Current Photo…", enabled: session.failure != nil) { [weak self] in
            if session.edits?.dirty == true || session.edits?.pending == true {
                self?.explainSaveFailure()
            } else if let photo = session.photo {
                session.select(photo)
            }
        }
        return menu
    }
    private func sortMenu() {
        let menu = NSMenu()
        let library = workspace.library
        for item in Sort.allCases {
            menu.entry(item.rawValue, checked: library.sort == item) {
                library.sort = item
                library.refresh()
            }
        }
        menu.addItem(.separator())
        menu.entry("Ascending", checked: library.ascending) {
            library.ascending.toggle()
            library.refresh()
        }
        menu.pop(under: workspace.footer.sort)
    }
}
