import Foundation

enum Sort: String, CaseIterable, Sendable {
    case name = "File Name"
    case modified = "Date Modified"
    case size = "File Size"
    case rating = "Rating"
    case type = "File Type"
}

struct LibraryFilter: Equatable, Sendable {
    var search = ""
    var flag: String?
    var minimum = 0
    var editedOnly = false
    var folder: URL?
    var active: Bool { !search.isEmpty || flag != nil || minimum > 0 || editedOnly || folder != nil }
    func matches(_ item: Photo) -> Bool {
        if let folder, item.url.deletingLastPathComponent().standardizedFileURL != folder.standardizedFileURL {
            return false
        }
        if let flag, item.flag != flag { return false }
        return (!editedOnly || item.edited) && item.rating >= minimum
            && (search.isEmpty || item.name.localizedCaseInsensitiveContains(search))
    }
}

@MainActor final class Library {
    private(set) var all = [Photo]()
    private(set) var visible = [Photo]()
    private(set) var selected = Set<UInt64>()
    private(set) var primary: UInt64?
    private(set) var roots = [URL]()
    private(set) var opening = false
    private var rows = [UInt64: Int]()
    private var masterRows = [UInt64: Int]()
    private var anchor: UInt64?
    private var operation = UInt64(0)
    let writes = LibraryWrites()
    var filter = LibraryFilter()
    var sort: Sort = .name
    var ascending = true
    var changed: () -> Void = {}
    var selectionChanged: () -> Void = {}
    var onError: (Error) -> Void = { _ in }
    var replacing: (Bool) -> Bool = { _ in true }
    var willReplace: () async -> Bool = { true }

    var current: Photo? {
        guard let primary, let index = rows[primary] else { return nil }
        return visible[index]
    }
    var index: Int? { primary.flatMap { rows[$0] } }

    func open(_ urls: [URL], recursive: Bool, completed: @escaping () -> Void = {}) {
        operation &+= 1
        let request = operation
        opening = true
        changed()
        Task {
            defer {
                if request == operation {
                    opening = false
                    changed()
                }
            }
            guard await writes.drain(), request == operation,
                await willReplace(), request == operation else { return }
            do {
                let result = try await Engine.open(urls, recursive: recursive)
                guard request == operation, await willReplace(), request == operation else { return }
                guard replacing(result.count == 1 || (urls.count == 1 && !urls[0].hasDirectoryPath)) else {
                    throw EditorError(message: "The selection changed while this folder opened. Try again.")
                }
                all = result
                roots = urls
                masterRows = Dictionary(uniqueKeysWithValues: all.enumerated().map { ($1.id, $0) })
                filter = LibraryFilter()
                primary = nil
                anchor = nil
                selected.removeAll()
                refresh()
                completed()
            } catch  where request == operation { onError(error) } catch {}
        }
    }

    func refresh() {
        visible = all.filter(filter.matches)
        visible.sort { a, b in
            let l = ascending ? a : b
            let r = ascending ? b : a
            switch sort {
            case .modified where l.modified != r.modified: return l.modified < r.modified
            case .size where l.size != r.size: return l.size < r.size
            case .rating where l.rating != r.rating: return l.rating < r.rating
            case .type where l.type != r.type: return l.type < r.type
            default:
                let cmp = l.name.localizedStandardCompare(r.name)
                return cmp == .orderedSame ? l.path < r.path : cmp == .orderedAscending
            }
        }
        rows = Dictionary(uniqueKeysWithValues: visible.enumerated().map { ($1.id, $0) })
        selected = selected.filter { rows[$0] != nil }
        if let focus = primary, rows[focus] != nil {
            selected.insert(focus)
        } else {
            primary = visible.first(where: { selected.contains($0.id) })?.id ?? visible.first?.id
            if let primary { selected.insert(primary) }
        }
        changed()
        selectionChanged()
    }

    func select(_ index: Int, extend: Bool = false, toggle: Bool = false) {
        guard visible.indices.contains(index) else { return }
        let id = visible[index].id
        if extend, let start = (anchor ?? primary).flatMap({ rows[$0] }) {
            selected = Set(visible[min(index, start)...max(index, start)].map(\.id))
            primary = id
        } else if toggle, selected.contains(id), selected.count > 1 {
            selected.remove(id)
            if primary == id { primary = visible.first(where: { selected.contains($0.id) })?.id }
        } else {
            if !toggle { selected.removeAll() }
            primary = id
            anchor = id
            selected.insert(id)
        }
        selectionChanged()
    }
    func restore(_ id: UInt64) {
        guard masterRows[id] != nil else { return }
        primary = id
        anchor = id
        selected = [id]
        if rows[id] == nil {
            filter = LibraryFilter()
            refresh()
        } else {
            selectionChanged()
        }
    }
    func selectAll() {
        selected = Set(visible.map(\.id))
        selectionChanged()
    }
    func advance(_ delta: Int, extend: Bool = false) {
        guard !visible.isEmpty else { return }
        select(min(visible.count - 1, max(0, (index ?? 0) + delta)), extend: extend)
    }
    func saved(_ photo: Photo) {
        guard let i = masterRows[photo.id], all[i].path == photo.path else { return }
        all[i].edited = photo.edited
        if filter.editedOnly {
            refresh()
            return
        }
        if let j = rows[photo.id] { visible[j].edited = photo.edited }
        changed()
    }

    func annotate(rating: Int? = nil, flag: String? = nil) {
        let ids = Array(selected)
        guard !ids.isEmpty else { return }
        guard !opening else {
            onError(EditorError(message: "Wait for the folder to open before rating photos."))
            return
        }
        writes.enqueue { [self] in
            do {
                _ = try await Engine.send(Command(op: .annotate, ids: ids, rating: rating, flag: flag), Bool.self)
                for id in ids {
                    guard let i = masterRows[id] else { continue }
                    if let rating { all[i].rating = rating }
                    if let flag { all[i].flag = flag }
                }
                refresh()
                return true
            } catch {
                onError(error)
                return false
            }
        }
    }
}
