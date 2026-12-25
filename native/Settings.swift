// 部材の設定と、材料と仕上げのウィンドウ。項目は Rust から受け取り、順に並べる。

import AppKit
import SwiftUI

enum Settings {
    static var haptic: Bool {
        get { UserDefaults.standard.object(forKey: "haptic") as? Bool ?? true }
        set { UserDefaults.standard.set(newValue, forKey: "haptic") }
    }
}

struct Field: Identifiable {
    let key, label, kind, unit: String
    let value: Any
    let options: [(id: Int, name: String)]
    let more, mixed: Bool
    var id: String { key + label }
    init(_ j: JSON) {
        key = j["key"] as? String ?? ""
        label = j["label"] as? String ?? ""
        kind = j["kind"] as? String ?? ""
        unit = j["unit"] as? String ?? ""
        value = j["value"] ?? ""
        options = (j["options"] as? [[Any]] ?? []).map { ($0[0] as? Int ?? 0, $0[1] as? String ?? "") }
        more = j["more"] as? Bool ?? false
        mixed = j["mixed"] as? Bool ?? false
    }
    var number: String {
        let v = value as? Double ?? 0
        return v == v.rounded() ? String(Int(v)) : String(format: "%g", (v * 1000).rounded() / 1000)
    }
}

/// 値を打つ欄。数値の欄では、使っている間だけ英数字の入力に切り替え、Enter 1回で確定する。
struct Entry: NSViewRepresentable {
    let text: String
    let placeholder: String
    let numeric: Bool
    let commit: (String) -> Void

    final class Input: NSTextField {
        var numeric = false
        override func becomeFirstResponder() -> Bool {
            let ok = super.becomeFirstResponder()
            // 欄どうしで入力用の部品を共有しているので、名前の欄では元に戻す
            (currentEditor() as? NSTextView)?.inputContext?.allowedInputSourceLocales = numeric ? [NSAllRomanInputSourcesLocaleIdentifier] : nil
            return ok
        }
    }
    final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: Entry
        init(_ p: Entry) { parent = p }
        func controlTextDidEndEditing(_ n: Notification) {
            guard let f = n.object as? NSTextField, f.stringValue != parent.text, !(f.stringValue.isEmpty && !parent.placeholder.isEmpty) else { return }
            parent.commit(f.stringValue)
        }
    }
    func makeCoordinator() -> Coordinator { Coordinator(self) }
    func makeNSView(context: Context) -> Input {
        let f = Input()
        f.numeric = numeric
        f.delegate = context.coordinator
        f.alignment = numeric ? .right : .left
        f.font = numeric ? .monospacedDigitSystemFont(ofSize: 13, weight: .regular) : .systemFont(ofSize: 13)
        f.lineBreakMode = .byTruncatingTail
        f.cell?.sendsActionOnEndEditing = false
        return f
    }
    func updateNSView(_ f: Input, context: Context) {
        context.coordinator.parent = self
        f.placeholderString = placeholder
        if f.currentEditor() == nil || context.coordinator.parent.text != f.stringValue && !(f.window?.firstResponder is NSTextView) { f.stringValue = text }
    }
}

@Observable @MainActor
final class FormModel {
    var tool = ""
    var title = ""
    var selection = false
    var own: [Field] = []
    var shared: [Field] = []
    var types: Field?
    var name = ""
    var used = 0
    var more = false

    func take(_ j: JSON) {
        title = j["title"] as? String ?? ""
        selection = j["selection"] as? Bool ?? false
        own = (j["own"] as? [JSON] ?? []).map(Field.init)
        shared = (j["shared"] as? [JSON] ?? []).map(Field.init)
        types = (j["types"] as? JSON).map(Field.init)
        name = j["name"] as? String ?? ""
        used = j["used"] as? Int ?? 0
    }
    func reload() { if let j = Engine.shared.ask(["do": "form", "tool": tool]) as? JSON { take(j) } }
    func send(_ what: String, _ j: JSON) {
        Engine.shared.ask(j.merging(["do": what, "tool": tool]) { a, _ in a })
        reload()
    }
}

struct FieldRow: View {
    let field: Field
    let send: (Any) -> Void
    var body: some View {
        LabeledContent(field.label) {
            switch field.kind {
            case "switch":
                Toggle(field.label, isOn: Binding(get: { field.value as? Bool ?? false }, set: { send($0) })).labelsHidden()
            case "choice":
                Picker(field.label, selection: Binding(get: { field.mixed ? -1 : field.value as? Int ?? 0 }, set: { send($0) })) {
                    if field.mixed { Text("（複数）").tag(-1) }
                    ForEach(field.options, id: \.id) { Text($0.name).tag($0.id) }
                }.labelsHidden().fixedSize()
            case "note":
                Text(field.value as? String ?? "").foregroundStyle(.secondary)
            default:
                HStack(spacing: 4) {
                    Entry(text: field.mixed ? "" : field.kind == "number" ? field.number : field.value as? String ?? "", placeholder: field.mixed ? "複数" : "", numeric: field.kind == "number") { send($0) }
                        .frame(width: field.kind == "number" ? 92 : 170)
                        .accessibilityLabel(field.label)
                    Text(field.unit.isEmpty ? " " : field.unit).foregroundStyle(.secondary).frame(width: 26, alignment: .leading)
                }
            }
        }
    }
}

struct FormView: View {
    @Bindable var form: FormModel
    let model: Model
    var body: some View {
        Form {
            if let t = form.types {
                Section { FieldRow(field: t) { form.send("type", ["id": $0]) } }
            }
            if !form.own.isEmpty {
                Section(form.selection ? "この部材だけ" : "次に描く部材") {
                    ForEach(form.own.filter { !$0.more }) { f in FieldRow(field: f) { form.send("own", ["key": f.key, "value": $0]) } }
                    if form.own.contains(where: \.more) {
                        DisclosureGroup("詳しい設定", isExpanded: $form.more) {
                            ForEach(form.own.filter(\.more)) { f in FieldRow(field: f) { form.send("own", ["key": f.key, "value": $0]) } }
                        }
                    }
                }
            }
            if !form.shared.isEmpty {
                Section {
                    ForEach(form.shared) { f in FieldRow(field: f) { form.send("shared", ["key": f.key, "value": $0]) } }
                    Button(form.selection ? "選んだ部材だけ別の符号にする" : "この符号を複製") { form.send("split", [:]) }
                } header: { Text("符号 \(form.name)（\(form.used)か所に反映）") }
            }
        }
        .formStyle(.grouped)
        .controlSize(.small)
        .onChange(of: model.form) { form.reload() }
        .onChange(of: model.tool) { if model.tool != "Select", model.tool != form.tool { form.tool = model.tool }; form.reload() }
        .frame(minWidth: 330, minHeight: 300)
    }
}

/// 材料と仕上げ
struct FinishView: View {
    struct Row: Identifiable, Hashable { let id: Int; let name, role: String; let two: Bool; let outer, inner: Int }
    let model: Model
    @State private var rows: [Row] = []
    @State private var list: [(id: Int, name: String, color: Color)] = []
    @State private var selection = false
    @State private var row: Int?
    @State private var inner = false
    @State private var word = ""

    var body: some View {
        HSplitView {
            List(rows, selection: $row) { r in
                VStack(alignment: .leading, spacing: 1) {
                    Text(r.name)
                    Text("\(r.role)　\(name(r.outer))\(r.two && r.inner > 0 ? "／\(name(r.inner))" : "")").font(.caption).foregroundStyle(.secondary)
                }.tag(r.id)
            }.frame(minWidth: 170, idealWidth: 190)
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    if current?.two == true {
                        Picker("面", selection: $inner) { Text(outerName).tag(false); Text(innerName).tag(true) }.pickerStyle(.segmented).labelsHidden().fixedSize()
                    }
                    TextField("仕上げを探す", text: $word).textFieldStyle(.roundedBorder)
                }
                ScrollView {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 132), spacing: 4)], alignment: .leading, spacing: 4) {
                        swatch(0, inner ? "反対の面と同じ" : "材料の色", .clear)
                        ForEach(list.filter { word.isEmpty || $0.name.localizedStandardContains(word) }, id: \.id) { swatch($0.id, $0.name, $0.color) }
                    }
                }
            }.padding(12).frame(minWidth: 300)
        }
        .frame(minWidth: 520, minHeight: 360)
        .onAppear(perform: load)
        .onChange(of: model.form) { load() }
    }
    private var current: Row? { rows.first { $0.id == row } }
    private var outerName: String { current?.role == "壁" ? "外側" : "上面" }
    private var innerName: String { current?.role == "壁" ? "内側" : "下面" }
    private func name(_ n: Int) -> String { list.first { $0.id == n }?.name ?? "材料の色" }
    private func swatch(_ n: Int, _ name: String, _ color: Color) -> some View {
        let on = current.map { (inner ? $0.inner : $0.outer) == n } ?? false
        return Button {
            guard let row else { return }
            Engine.shared.ask(["do": "finish", "id": row, "inner": inner, "n": n])
            load()
        } label: {
            HStack(spacing: 6) {
                Rectangle().fill(color).border(.separator).frame(width: 20, height: 20)
                Text(name).lineLimit(1)
                Spacer(minLength: 0)
            }.padding(4).background(on ? Color.accentColor.opacity(0.22) : .clear).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityAddTraits(on ? .isSelected : [])
    }
    private func load() {
        guard let j = Engine.shared.ask(["do": "finishes"]) as? JSON else { return }
        rows = (j["rows"] as? [JSON] ?? []).map { Row(id: $0["id"] as? Int ?? 0, name: $0["name"] as? String ?? "", role: $0["role"] as? String ?? "", two: $0["two"] as? Bool ?? false, outer: $0["outer"] as? Int ?? 0, inner: $0["inner"] as? Int ?? 0) }
        if list.isEmpty {
            list = (j["finishes"] as? [JSON] ?? []).map {
                let c = $0["rgb"] as? [Int] ?? [0, 0, 0]
                return ($0["id"] as? Int ?? 0, $0["name"] as? String ?? "", Color(red: Double(c[0]) / 255, green: Double(c[1]) / 255, blue: Double(c[2]) / 255))
            }
        }
        if !rows.contains(where: { $0.id == row }) { row = rows.first?.id }
    }
}

/// 道具と機能を名前で探す
struct SearchView: View {
    let model: Model
    let done: () -> Void
    @State private var word = ""
    @State private var pick: String?
    @FocusState private var focus: Bool
    var body: some View {
        VStack(spacing: 0) {
            TextField("道具や機能を名前で探す", text: $word).textFieldStyle(.plain).font(.title3).padding(12).focused($focus)
                .onSubmit { go(pick ?? found.first?.id) }
                .onKeyPress(.downArrow) { move(1) }.onKeyPress(.upArrow) { move(-1) }
                .onKeyPress(.escape) { done(); return .handled }
            Divider()
            List(found, selection: $pick) { i in
                HStack { Text(i.name); Spacer(); Text(i.key).foregroundStyle(.secondary) }.contentShape(Rectangle()).onTapGesture { go(i.id) }
            }
        }
        .frame(width: 440, height: 340).onAppear { focus = true }.onChange(of: word) { pick = found.first?.id }
    }
    private var found: [Item] {
        let all = model.tools.map { t in var t = t; t = Item(["id": "Tool(\(t.id))", "name": t.name, "key": t.key, "alias": t.alias]); return t } + model.actions.filter { $0.id != "Palette" }
        return word.isEmpty ? all : all.filter { $0.name.localizedStandardContains(word) || $0.alias.localizedStandardContains(word) }
    }
    private func move(_ n: Int) -> KeyPress.Result {
        let f = found
        guard !f.isEmpty else { return .handled }
        let i = f.firstIndex { $0.id == pick } ?? -1
        pick = f[min(max(i + n, 0), f.count - 1)].id
        return .handled
    }
    private func go(_ id: String?) { done(); if let id { Engine.shared.run(id) } }
}
