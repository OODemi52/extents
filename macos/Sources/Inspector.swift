import AppKit

final class Inspector: Pane {
    let session: EditingSession
    let title = label("Adjustments", 13, weight: .semibold)
    let close = Tool("xmark", "Close Adjustments", size: 12)
    let undo = Tool("arrow.uturn.backward", "Undo", size: 13)
    let redo = Tool("arrow.uturn.forward", "Redo", size: 13)
    let options = Tool("ellipsis", "Edit actions", size: 15)
    let chooser = Tool("chevron.down", "Scope", title: "Histogram", size: 9)
    let low = Tool("triangle.lefthalf.filled", "Show clipped shadows", size: 11)
    let high = Tool("triangle.righthalf.filled", "Show clipped highlights", size: 11)
    let plot = ScopePlot()
    let divider = Divider()
    let adjustments: AdjustmentList
    let scroll: Scroll
    let scrollEnd = Divider()
    var showOptions: (Tool) -> Void = { _ in }

    init(_ session: EditingSession) {
        self.session = session
        adjustments = AdjustmentList(session)
        scroll = Scroll(adjustments)
        super.init()
        chooser.imagePosition = .imageTrailing
        chooser.alignment = .left
        add(title, close, undo, redo, options, chooser, low, high, plot, divider, scroll, scrollEnd)
        chooser.run = { [weak self] in
            guard let self else { return }
            plot.choices().pop(under: chooser)
        }
        plot.changed = { [weak self] kind in self?.chooser.title = kind.title }
        low.run = { [weak self] in
            session.shadows.toggle()
            self?.low.active = session.shadows
            session.applyClipping()
        }
        high.run = { [weak self] in
            session.highlights.toggle()
            self?.high.active = session.highlights
            session.applyClipping()
        }
        undo.run = { session.undo() }
        redo.run = { session.redo() }
        options.run = { [weak self] in
            guard let self else { return }
            showOptions(options)
        }
        update()
    }

    override func layout() {
        super.layout()
        let w = bounds.width - 40
        title.place(20, 9, w - 119, 20)
        undo.place(w - 90, 4, 26, 28)
        redo.place(w - 63, 4, 26, 28)
        options.place(w - 36, 4, 26, 28)
        close.place(w - 8, 4, 28, 28)
        chooser.place(20, 38, 137, 22)
        low.place(w - 33, 35, 25, 25)
        high.place(w - 5, 35, 25, 25)
        // Continuous height avoids a jump through the old compact breakpoint.
        let height = max(67, min(146, 106 + (bounds.height - 700) * 0.43))
        plot.place(20, 64, w, height)
        let start = round(75 + height)
        divider.place(20, start - 3, w, 0.75)
        scroll.place(0, start, bounds.width, bounds.height - start)
        adjustments.measure(width: bounds.width)
        scrollEnd.place(20, bounds.height - 1, w, 0.5)
    }

    func update() {
        let enabled = session.canEdit
        undo.isEnabled = enabled && session.edits?.canUndo == true
        redo.isEnabled = enabled && session.edits?.canRedo == true
        low.isEnabled = enabled
        high.isEnabled = enabled
        adjustments.update()
        if !session.developed { plot.refresh(nil) }
    }
}

final class AdjustmentList: Pane {
    let rows = Dictionary(uniqueKeysWithValues: Adjustment.allCases.map { ($0, AdjustmentRow($0)) })
    private let basics = Tool("sun.max", "Toggle basic adjustments", title: "Basic Adjustments", size: 14)
    private let color = Tool("paintpalette", "Toggle color", title: "Color", size: 14)
    private let toneChevron = Tool("chevron.up", "Toggle basic adjustments", size: 11)
    private let colorChevron = Tool("chevron.up", "Toggle color", size: 11)
    private let split = Divider()
    private let white = label("White balance", 12.5)
    private let preset = Tool("chevron.down", "White balance", title: "As Shot", size: 10)
    let picker = Tool("eyedropper", "Pick a neutral point", size: 14)
    private let session: EditingSession
    private var showTone = true, showColor = true
    private static let tones: [Adjustment] = [.exposure, .contrast, .highlights, .shadows, .whites, .blacks]
    private static let colors: [Adjustment] = [.temperature, .tint, .vibrance, .saturation]

    init(_ session: EditingSession) {
        self.session = session
        super.init()
        add(basics, color, toneChevron, colorChevron, split, white, preset, picker)
        for field in Adjustment.allCases {
            guard let row = rows[field] else { continue }
            addSubview(row)
            row.apply = { session.adjust($0, $1, grouping: $2) }
            row.slider.finished = { session.endGesture() }
            row.slider.reset = { session.reset(field) }
        }
        for button in [basics, color] {
            button.alignment = .left
            button.font = .systemFont(ofSize: 13, weight: .semibold)
        }
        basics.run = { [weak self] in
            guard let self else { return }
            showTone.toggle()
            measure(width: bounds.width)
        }
        toneChevron.run = basics.run
        color.run = { [weak self] in
            guard let self else { return }
            showColor.toggle()
            measure(width: bounds.width)
        }
        colorChevron.run = color.run
        preset.imagePosition = .imageTrailing
        preset.run = { [weak self] in self?.whiteMenu() }
        picker.run = { [weak self] in
            session.stage.picking.toggle()
            self?.picker.active = session.stage.picking
            session.stage.window?.makeFirstResponder(session.stage)
        }
    }

    private func whiteMenu() {
        let selected = session.edits?.current.recipe.white_balance?.mode ?? session.balance?.mode ?? .asShot
        let menu = NSMenu()
        for mode in Illuminant.allCases where mode != .custom {
            menu.entry(mode.title, checked: selected == mode) { [weak self] in self?.session.setWhite(mode) }
        }
        menu.pop(under: preset)
    }

    func update() {
        let recipe = session.edits?.current.recipe ?? Recipe()
        let source = session.balance
        for (field, row) in rows {
            row.show(recipe.value(field, source), enabled: session.canEdit && (!field.balance || source != nil))
        }
        preset.title = (recipe.white_balance?.mode ?? source?.mode ?? .asShot).title
        preset.isEnabled = session.canEdit && source != nil
        picker.isEnabled = preset.isEnabled
        picker.active = session.stage.picking
    }

    func measure(width: CGFloat) {
        let w = width - 40
        var y: CGFloat = 0
        func heading(_ button: Tool, _ chevron: Tool, open: Bool) {
            button.place(19, y, w - 28, 32)
            chevron.image = symbol(open ? "chevron.up" : "chevron.down", 11)
            chevron.place(width - 45, y + 2, 28, 28)
            y += 34
        }
        func group(_ fields: [Adjustment], open: Bool) {
            for field in fields {
                guard let row = rows[field] else { continue }
                row.isHidden = !open
                guard open else { continue }
                row.place(20, y, w, 40)
                y += 40
            }
        }
        heading(basics, toneChevron, open: showTone)
        group(Self.tones, open: showTone)
        split.place(20, y + 4, w, 0.75)
        y += 9
        heading(color, colorChevron, open: showColor)
        for view in [white, preset, picker] { view.isHidden = !showColor }
        if showColor {
            white.place(20, y, 110, 24)
            preset.place(width - 163, y, 113, 24)
            picker.place(width - 48, y - 2, 28, 28)
            y += 27
        }
        group(Self.colors, open: showColor)
        setFrameSize(NSSize(width: width, height: y + 5))
    }
}
