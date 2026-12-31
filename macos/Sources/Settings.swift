import AppKit

extension Application {
    func settings() {
        guard let host = workspace.window, host.attachedSheet == nil else { return }
        let panel = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: 465, height: 320), styleMask: [.titled, .closable],
            backing: .buffered, defer: false)
        panel.title = "Extents Settings"
        panel.isReleasedWhenClosed = false
        preferences = panel
        let content = Pane()
        panel.contentView = content
        let defaults = UserDefaults.standard
        for (i, pair) in [
            ("solid", "Solid window background"), ("reduceMotion", "Reduce panel motion"),
            ("recursive", "Include subfolders when opening a folder"),
        ].enumerated() {
            let button = NSButton(
                checkboxWithTitle: pair.1, target: self,
                action: #selector(changeSetting(_:)))
            button.identifier = .init(rawValue: pair.0)
            button.state = defaults.bool(forKey: pair.0) ? .on : .off
            content.addSubview(button)
            button.place(25, 24 + CGFloat(i * 33), 415, 26)
        }
        let line = Divider()
        let title = label("Preview and thumbnail cache", 14, weight: .semibold)
        let size = label("Calculating…", 12, color: Theme.secondary)
        let clear = Tool("trash", "Clear generated images", title: " Clear", size: 13)
        let note = label("Edits live in .exts files beside your photos.", 12, color: Theme.secondary)
        let done = Tool("", "Done", title: "Done")
        done.prominent = true
        done.run = { [weak panel] in if let panel { panel.sheetParent?.endSheet(panel) } }
        done.keyEquivalent = "\r"
        content.add(line, title, size, clear, note, done)
        line.place(25, 139, 415, 1)
        title.place(25, 162, 310, 22)
        size.place(25, 191, 301, 19)
        clear.place(336, 166, 95, 35)
        note.place(25, 226, 417, 19)
        done.place(334, 265, 99, 32)
        Task {
            do {
                let bytes = try await Engine.send(Command(op: .cacheSize), Int64.self)
                size.stringValue = ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
            } catch { size.stringValue = error.localizedDescription }
        }
        clear.run = { [weak self, weak clear] in
            guard let self else { return }
            clear?.isEnabled = false
            Task {
                do {
                    _ = try await Engine.send(Command(op: .clearCache), Bool.self)
                    self.workspace.thumbs.clear()
                    size.stringValue = "Cache cleared"
                } catch { size.stringValue = error.localizedDescription }
                clear?.isEnabled = true
            }
        }
        host.beginSheet(panel)
    }

    @objc private func changeSetting(_ sender: NSButton) {
        guard let key = sender.identifier?.rawValue else { return }
        UserDefaults.standard.set(sender.state == .on, forKey: key)
        workspace.applySettings()
    }
}
