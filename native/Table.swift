// 一覧表。行の多い建物でも軽く動くように、見えている行だけを作る NSTableView を使う。

import AppKit
import SwiftUI

/// 表1つ分の内容
struct TableData: Equatable {
    var head: [String] = []
    var widths: [Double] = []
    var rows: [[String]] = []
    var note = ""
    init() {}
    init(_ j: JSON) {
        head = j["head"] as? [String] ?? []
        widths = j["widths"] as? [Double] ?? []
        rows = j["rows"] as? [[String]] ?? []
        note = j["note"] as? String ?? ""
    }
}

/// 一覧表の画面：行の数、注記、CSV の書き出し、表
struct TablePage: View {
    let model: Model
    @State private var data = TableData()
    /// 表を計算している間の説明
    @State private var wait: String?
    @State private var shown: Int?
    var body: some View {
        VStack(spacing: 0) {
            HStack {
                if let wait {
                    ProgressView().controlSize(.small)
                    Text(wait).foregroundStyle(.secondary)
                } else {
                    Text("\(data.rows.count) 行").foregroundStyle(.secondary)
                    Text(data.note).foregroundStyle(.secondary).lineLimit(1).help(data.note)
                }
                Spacer()
                Button("CSVに書き出す…") { Engine.shared.ask(["do": "csv"]) }
            }.padding(.horizontal, 12).padding(.vertical, 6)
            Divider()
            Grid2(data: data)
        }
        .background(.background)
        .onAppear(perform: load).onChange(of: model.table) { load() }.onChange(of: model.form) { load() }
    }
    private func load() {
        guard let j = Engine.shared.ask(["do": "rows"]) as? JSON else { return }
        wait = j["wait"] as? String
        // 編集した後の計算では、終わるまで前の表を残す。別の表に替えたときは、前の表を消す。
        if wait == nil || shown != model.table { data = TableData(j) }
        shown = model.table
    }
}

/// 表の本体。見出しでの並べ替えと、選んだ行のコピーができる。
struct Grid2: NSViewRepresentable {
    let data: TableData

    /// ⌘C を受け取れるようにした表
    final class Sheet: NSTableView {
        /// 選んだ行を、表計算ソフトに貼れるタブ区切りの文字にする
        @objc func copy(_ sender: Any?) {
            guard let c = delegate as? Coordinator else { return }
            let text = selectedRowIndexes.map { c.rows[$0].joined(separator: "\t") }.joined(separator: "\n")
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
        }
    }

    /// 行の表示と並べ替え。right は、右にそろえる数値の列か。
    final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate {
        var data = TableData()
        var rows: [[String]] = []
        var right: [Bool] = []

        /// 桁区切りのコンマを除いて数値にする
        static func number(_ s: String) -> Double? { Double(s.replacingOccurrences(of: ",", with: "")) }

        func numberOfRows(in t: NSTableView) -> Int { rows.count }
        func tableView(_ t: NSTableView, viewFor c: NSTableColumn?, row: Int) -> NSView? {
            guard let c, let k = Int(c.identifier.rawValue) else { return nil }
            let v = t.makeView(withIdentifier: c.identifier, owner: nil) as? NSTableCellView ?? cell(c.identifier, k)
            v.textField?.stringValue = k < rows[row].count ? rows[row][k] : ""
            return v
        }
        private func cell(_ id: NSUserInterfaceItemIdentifier, _ k: Int) -> NSTableCellView {
            let v = NSTableCellView(), f = NSTextField(labelWithString: "")
            v.identifier = id
            f.font = .monospacedDigitSystemFont(ofSize: TEXT, weight: .regular)
            f.alignment = right[k] ? .right : .left
            f.lineBreakMode = .byTruncatingTail
            f.translatesAutoresizingMaskIntoConstraints = false
            v.addSubview(f)
            v.textField = f
            NSLayoutConstraint.activate([f.leadingAnchor.constraint(equalTo: v.leadingAnchor, constant: 2), f.trailingAnchor.constraint(equalTo: v.trailingAnchor, constant: -2), f.centerYAnchor.constraint(equalTo: v.centerYAnchor)])
            return v
        }
        /// 見出しを押すと並べ替える。数値の列は大きさの順にする。
        func tableView(_ t: NSTableView, sortDescriptorsDidChange old: [NSSortDescriptor]) { sort(t.sortDescriptors.first); t.reloadData() }
        func sort(_ s: NSSortDescriptor?) {
            rows = data.rows
            guard let s, let k = s.key.flatMap(Int.init), k < data.head.count else { return }
            rows.sort { a, b in
                let (a, b) = (k < a.count ? a[k] : "", k < b.count ? b[k] : "")
                if right[k], let x = Self.number(a), let y = Self.number(b) { return s.ascending ? x < y : x > y }
                let o = a.localizedStandardCompare(b)
                return s.ascending ? o == .orderedAscending : o == .orderedDescending
            }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }
    func makeNSView(context: Context) -> NSScrollView {
        let t = Sheet(), s = NSScrollView()
        (t.dataSource, t.delegate) = (context.coordinator, context.coordinator)
        t.usesAlternatingRowBackgroundColors = true
        t.allowsMultipleSelection = true
        t.columnAutoresizingStyle = .noColumnAutoresizing
        t.rowHeight = 20
        t.style = .fullWidth
        s.documentView = t
        s.hasVerticalScroller = true
        s.hasHorizontalScroller = true
        return s
    }
    /// 内容が変わったときだけ書き換える。見出しが同じなら、列の幅と並べ替えの指定を残す。
    func updateNSView(_ s: NSScrollView, context: Context) {
        let c = context.coordinator
        guard let t = s.documentView as? NSTableView, c.data != data else { return }
        let heads = c.data.head != data.head
        c.data = data
        if heads {
            t.sortDescriptors = []
            t.tableColumns.forEach(t.removeTableColumn)
            c.right = data.head.indices.map { k in
                let v = data.rows.prefix(50).compactMap { k < $0.count && !$0[k].isEmpty ? $0[k] : nil }
                return !v.isEmpty && v.allSatisfy { Coordinator.number($0) != nil }
            }
            for (k, h) in data.head.enumerated() {
                let col = NSTableColumn(identifier: .init("\(k)"))
                col.title = h
                // 中身が切れない幅にする。長い説明の列は途中までにする。
                let font = [NSAttributedString.Key.font: NSFont.systemFont(ofSize: TEXT)]
                let widest = data.rows.prefix(300).map { k < $0.count ? ($0[k] as NSString).size(withAttributes: font).width : 0 }.max() ?? 0
                col.width = min(max(widest + 14, (h as NSString).size(withAttributes: font).width + 34, 50), 420)
                col.headerCell.alignment = c.right[k] ? .right : .left
                col.sortDescriptorPrototype = NSSortDescriptor(key: "\(k)", ascending: true)
                t.addTableColumn(col)
            }
        }
        c.sort(t.sortDescriptors.first)
        t.reloadData()
    }
}
