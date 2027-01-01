// Rust が並べた項目を表示する共通の画面。道具の設定、図面、レンダリング、点検などは、すべてこの部品で表示する。

import AppKit
import SwiftUI

/// 一覧の項目の1行。check があれば、先頭にチェックの欄を付ける。
struct Line {
    let text, detail: String
    let on: Bool
    let check: Bool?
}

/// 画面の項目1つ。kind（number、choice、heading など）で表示の仕方が決まる。並べるのは src/app/page.rs。
struct Row: Identifiable {
    let id, kind, label, unit, hint, help, shown: String
    let value: Any?
    let options, hints: [String]
    let lines: [Line]
    let rows: [Row]
    let min, max, step: Double
    let off, mixed, live: Bool
    init(_ j: JSON) {
        func text(_ k: String) -> String { j[k] as? String ?? "" }
        (id, kind, label) = (text("id"), text("kind"), text("label"))
        (unit, hint, help, shown) = (text("unit"), text("hint"), text("help"), text("shown"))
        value = j["value"]
        options = j["options"] as? [String] ?? []
        hints = j["hints"] as? [String] ?? []
        lines = (j["lines"] as? [JSON] ?? []).map { Line(text: $0["text"] as? String ?? "", detail: $0["detail"] as? String ?? "", on: $0["on"] as? Bool ?? false, check: $0["check"] as? Bool) }
        rows = (j["rows"] as? [JSON] ?? []).map(Row.init)
        (min, max, step) = (j["min"] as? Double ?? 0, j["max"] as? Double ?? 1, j["step"] as? Double ?? 0.1)
        off = j["off"] as? Bool ?? false
        mixed = j["mixed"] as? Bool ?? false
        live = j["live"] as? Bool ?? false
    }
}

/// 小数は3桁までにし、余分な 0 を付けない
func plain(_ v: Any?) -> String {
    let v = v as? Double ?? 0
    return v == v.rounded() && abs(v) < 1e15 ? String(Int(v)) : String(format: "%.10g", (v * 1000).rounded() / 1000)
}

/// 1つの画面の項目と、Rust とのやり取り
@Observable @MainActor
final class PageModel {
    let name: String
    var tool = ""
    var title = ""
    var rows: [Row] = []
    /// 折りたたみの開閉。操作したものだけを保存する。
    var open: [String: Bool] = [:]
    init(_ name: String) { self.name = name }

    /// 項目を読み直す。event が [項目の名前, 値] なら、その変更を反映してから読む。
    func load(_ event: [Any]? = nil) {
        var j: JSON = ["do": "page", "name": name, "tool": tool]
        if let event { j["event"] = event }
        guard let p = Engine.shared.ask(j) as? JSON else { return }
        let t = p["title"] as? String ?? ""
        if t != title { title = t }
        rows = (p["rows"] as? [JSON] ?? []).map(Row.init)
    }
    func send(_ id: String, _ v: Any) { load([id, v]) }

    /// 見出しで区切ったまとまり
    var sections: [(id: String, title: String, rows: [Row])] {
        var out: [(id: String, title: String, rows: [Row])] = []
        for r in rows {
            if r.kind == "heading" { out.append((r.id, r.label, [])) } else {
                if out.isEmpty { out.append(("", "", [])) }
                out[out.count - 1].rows.append(r)
            }
        }
        return out.filter { !$0.rows.isEmpty }
    }
}

/// 項目を見出しごとに区切って並べる
struct PageView: View {
    let page: PageModel
    let model: Model
    var body: some View {
        Form {
            ForEach(page.sections, id: \.id) { s in
                if s.title.isEmpty { Section { rows(s.rows) } } else { Section { rows(s.rows) } header: { Text(s.title).font(.base.weight(.semibold)) } }
            }
        }
        .formStyle(.grouped).controlSize(.small)
        .onAppear { page.load() }
        .onChange(of: model.form) { page.load() }
        .onChange(of: model.tick) { page.load() }
        .onChange(of: model.tool) {
            if page.name == "tool", model.tool != "Select" { page.tool = model.tool }
            page.load()
        }
    }
    private func rows(_ list: [Row]) -> some View { ForEach(list) { RowView(row: $0, page: page) } }
}

/// 項目1つの表示と入力
struct RowView: View {
    let row: Row
    let page: PageModel
    private func send(_ v: Any) { page.send(row.id, v) }

    var body: some View {
        content.disabled(row.off).help(row.help)
    }

    @ViewBuilder private var content: some View {
        switch row.kind {
        case "note": Text(row.label).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        case "warn": Label(row.label, systemImage: "exclamationmark.triangle").foregroundStyle(.red).fixedSize(horizontal: false, vertical: true)
        case "info": LabeledContent(row.label) { Text(row.value as? String ?? "").textSelection(.enabled).multilineTextAlignment(.trailing) }
        case "progress": ProgressView(row.label, value: row.value as? Double ?? 0)
        case "number":
            LabeledContent(row.label) {
                HStack(spacing: 4) {
                    entry(row.mixed ? "" : plain(row.value), row.mixed ? "複数" : "", 78, row.label) { send($0) }
                    Text(row.unit.isEmpty ? " " : row.unit).foregroundStyle(.secondary).frame(minWidth: 22, alignment: .leading)
                }
            }
        case "numbers":
            LabeledContent(row.label) {
                HStack(spacing: 4) {
                    ForEach(Array((row.value as? [Any] ?? []).enumerated()), id: \.offset) { i, v in
                        entry(plain(v), "", row.hints.count > 2 ? 54 : 68, row.hints[i]) { send([i, $0]) }.help(row.hints[i])
                    }
                }
            }
        case "text":
            LabeledContent(row.label) {
                Entry(text: row.value as? String ?? "", placeholder: row.hint, numeric: false) { send($0) }
                    .frame(minWidth: 90, maxWidth: 190).accessibilityLabel(row.label)
            }
        case "check": Toggle(row.label, isOn: Binding(get: { row.value as? Bool ?? false }, set: { send($0) }))
        case "choice":
            Picker(row.label, selection: index) {
                if index.wrappedValue < 0 { Text(row.mixed ? "（複数）" : "—").tag(-1) }
                options
            }
        case "switch": LabeledContent(row.label) { Segments(names: row.options, at: index) }.accessibilityRepresentation { Picker(row.label, selection: index) { options }.pickerStyle(.segmented) }
        case "slide": Slide(row: row, send: send)
        case "color": Swatch(label: row.label, rgb: row.value as? [Int] ?? [0, 0, 0]) { send($0) }
        case "buttons":
            // 名前が長くて1行に入らないときは縦に並べる
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 6) { buttons; Spacer(minLength: 0) }
                VStack(alignment: .leading, spacing: 6) { buttons }
            }
        case "main": Button(row.label) { send(0) }.buttonStyle(.borderedProminent).controlSize(.regular)
        case "list": ForEach(Array(row.lines.enumerated()), id: \.offset) { i, l in line(i, l) }
        case "fold":
            // 中の項目も、ほかの項目と同じ行として並べる。DisclosureGroup に入れると、最初の項目の上端が欠ける。
            let open = page.open[row.id] ?? (row.value as? Bool ?? false)
            Button { withAnimation { page.open[row.id] = !open } } label: {
                HStack(spacing: 6) {
                    Image(systemName: "chevron.right").font(.system(size: 9, weight: .bold)).rotationEffect(.degrees(open ? 90 : 0)).frame(width: 10)
                    Text(row.label).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 0)
                }.contentShape(.rect)
            }.buttonStyle(.plain).accessibilityValue(open ? "展開中" : "折りたたみ中")
            if open { ForEach(row.rows) { RowView(row: $0, page: page) } }
        default: EmptyView()
        }
    }

    private var index: Binding<Int> {
        Binding(get: { row.mixed ? -1 : row.value as? Int ?? -1 }, set: { if $0 >= 0 { send($0) } })
    }
    private var options: some View { ForEach(Array(row.options.enumerated()), id: \.offset) { Text($1).tag($0) } }
    private var buttons: some View { ForEach(Array(row.options.enumerated()), id: \.offset) { i, n in Button(n) { send(i) }.fixedSize() } }
    private func entry(_ text: String, _ hint: String, _ width: CGFloat, _ name: String, _ done: @escaping (String) -> Void) -> some View {
        Entry(text: text, placeholder: hint, numeric: true, commit: done).frame(width: width).accessibilityLabel(name)
    }
    private func line(_ i: Int, _ l: Line) -> some View {
        HStack(spacing: 6) {
            if let c = l.check { Toggle(l.text, isOn: Binding(get: { c }, set: { send([i, $0]) })).labelsHidden().toggleStyle(.checkbox) }
            Button { send([i, NSNull()]) } label: {
                VStack(alignment: .leading, spacing: 1) {
                    Text(l.text)
                    if !l.detail.isEmpty { Text(l.detail).foregroundStyle(.secondary) }
                }.padding(.vertical, 1).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }.buttonStyle(.plain).accessibilityAddTraits(l.on ? .isSelected : [])
        }.listRowBackground(l.on ? Color.accentColor.opacity(0.2) : nil)
    }
}

/// 2〜4個から1つを選ぶボタンの並び。標準の部品は両端が半円になるので、角の丸い長方形で描く。
struct Segments: View {
    let names: [String]
    @Binding var at: Int
    @Environment(\.isEnabled) private var enabled
    var body: some View {
        HStack(spacing: 2) {
            ForEach(Array(names.enumerated()), id: \.offset) { i, n in
                Button { at = i } label: {
                    Text(n).lineLimit(1).minimumScaleFactor(0.8).multilineTextAlignment(.center)
                        .padding(.horizontal, 9).frame(minWidth: 36, minHeight: 20).contentShape(.rect)
                        .foregroundStyle(i == at ? Color(nsColor: .alternateSelectedControlTextColor) : .primary)
                        .background(i == at ? Color.accentColor : .clear, in: .rect(cornerRadius: 5, style: .continuous))
                }.buttonStyle(.plain)
            }
        }
        .padding(2).background(.quaternary, in: .rect(cornerRadius: 7, style: .continuous)).opacity(enabled ? 1 : 0.5)
    }
}

/// つまみ。動かしている間は手元の値を表示し、必要なときだけ Rust に伝える。
struct Slide: View {
    let row: Row
    let send: (Any) -> Void
    @State private var held: Double?
    var body: some View {
        LabeledContent(row.label) {
            HStack(spacing: 6) {
                Slider(value: Binding(get: { held ?? (row.value as? Double ?? 0) }, set: { v in
                    held = v
                    if row.live { send(v) }
                }), in: row.min...row.max) { moving in
                    if !moving { if let v = held, !row.live { send(v) }; held = nil }
                }.labelsHidden().frame(minWidth: 80)
                if !row.shown.isEmpty { Text(row.shown).monospacedDigit().foregroundStyle(.secondary).frame(width: 50, alignment: .trailing) }
            }
        }
    }
}

/// 色の欄。色を選ぶ画面で動かしている間は伝えず、止まったときに1回だけ伝える。
struct Swatch: View {
    let label: String
    let rgb: [Int]
    let send: ([Int]) -> Void
    @State private var held: Color?
    @State private var wait: Task<Void, Never>?
    var body: some View {
        ColorPicker(label, selection: Binding(get: { held ?? Color(rgb: rgb) }, set: { c in
            held = c
            wait?.cancel()
            wait = Task {
                try? await Task.sleep(for: .milliseconds(350))
                guard !Task.isCancelled, let n = NSColor(c).usingColorSpace(.sRGB) else { return }
                send([n.redComponent, n.greenComponent, n.blueComponent].map { Int((min(max($0, 0), 1) * 255).rounded()) })
                held = nil
            }
        }), supportsOpacity: false)
    }
}

extension Color {
    init(rgb c: [Int]) { self.init(.sRGB, red: Double(c[0]) / 255, green: Double(c[1]) / 255, blue: Double(c[2]) / 255) }
}

/// 道具の代わりに左に置く、図面・レンダリング・見る画面の設定
struct SidePage: View {
    static let width: CGFloat = 290
    let page: PageModel
    let model: Model
    var body: some View {
        VStack(spacing: 0) {
            if page.name == "render", let w = model.work {
                VStack(alignment: .leading, spacing: 8) {
                    ProgressView(value: w.done) { Text(w.text).fixedSize(horizontal: false, vertical: true) }
                    if !w.button.isEmpty {
                        Button(w.button) { Engine.shared.ask(["do": "start"]) }
                            .buttonStyle(.borderedProminent).controlSize(.large).keyboardShortcut(.return, modifiers: .command).help("⌘Return")
                    }
                    HStack {
                        if w.busy { Button("中止") { Engine.shared.ask(["do": "stop"]) }.help("計算をやめ、そこまでの画像を残します") }
                        Button("画像を保存…") { Engine.shared.ask(["do": "picture"]) }.disabled(w.done == 0)
                        Button("コピー") { Engine.shared.copyPicture() }.disabled(w.done == 0).help("画像をコピーして、ほかのアプリに貼り付けます　⌘C")
                    }
                }.padding(12).frame(maxWidth: .infinity, alignment: .leading)
                Divider()
            }
            PageView(page: page, model: model)
        }.scrollContentBackground(.hidden).frame(width: Self.width)
    }
}
