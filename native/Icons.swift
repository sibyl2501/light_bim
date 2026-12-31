// 道具のアイコン。SF Symbols に建築の部材がないので、24×24 の線画をここで描く。

import SwiftUI

/// 書き方は SVG の path と同じ。使えるのは M、L、H、V、Q、Z（すべて絶対座標）。
let ICONS: [String: String] = [
    "Select": "M6 3 L6 19 L10.2 15.2 L12.8 21 L15.4 19.9 L12.8 14.2 L18.4 14 Z",
    "Trim": "M15 2 V22 M2 8 H15 M2 16 H8 M17.5 5.5 L22 10 M22 5.5 L17.5 10",
    "Line": "M6 18 L18 6 M3.5 18 H6 V20.5 H3.5 Z M18 3.5 H20.5 V6 H18 Z",
    "Column": "M12 2 L16 4 L12 6 L8 4 Z M8 4 V20 L12 22 L16 20 V4 M12 6 V22",
    "Beam": "M3 13 L7 15 V20 L3 18 Z M3 13 L17 5 L21 7 L7 15 M21 7 V12 L7 20",
    "Wall": "M4 7.5 L7 9 L21 4.5 L18 3 Z M4 7.5 V19.5 L7 21 V9 M7 21 L21 16.5 V4.5",
    "Slab": "M12 6.5 L22 11.5 L12 16.5 L2 11.5 Z M2 11.5 V14 L12 19 L22 14 V11.5 M12 16.5 V19",
    "Roof": "M2 13 L12 5 L22 13 M5 13 H19 M12 5 V13 M8 8.3 V13 M16 8.3 V13 M5 13 V20 M19 13 V20",
    "Stair": "M3 20 V16 H7.5 V12 H12 V8 H16.5 V4 H21 V20 Z",
    "Footing": "M9 3 V12 M15 3 V12 M5 12 H19 V16 H5 Z M3 16 H21 V20 H3 Z",
    "Slant": "M4 3 V21 M20 3 V21 M4 4.5 H20 M4 17.5 L17.6 4.5 M6.4 21 L20 8",
    "Spread": "M3 5 H21 M3 19 H21 M6 5 V19 M10 5 V19 M14 5 V19 M18 5 V19",
    "Void": "M12 5 L22 12 L12 19 L2 12 Z M12 9 L16.5 12 L12 15 L7.5 12 Z M12 9 V15 M7.5 12 H16.5",
    "Opening": "M3 4 H21 V20 H3 Z M7 7.5 H17 V16 H7 Z M12 7.5 V16",
    "Curtain": "M4 3 H20 V21 H4 Z M9.3 3 V21 M14.7 3 V21 M4 9 H20 M4 15 H20",
    "Railing": "M2 6 H22 M2 8 H22 M2 19 H22 M4 8 V19 M8 8 V19 M12 8 V19 M16 8 V19 M20 8 V19",
    "Object": "M7 3 V21 M7 12 H17 V21 M7 16.5 H17 M7 3 H9.5 V12",
    "Room": "M13 20 H20 V4 H4 V20 H8 M8 20 V15 M8 15 Q13 15 13 20",
    "Dim": "M4 6 V19 M20 6 V19 M4 13 H20 M2.3 14.7 L5.7 11.3 M18.3 14.7 L21.7 11.3",
    "Underlay": "M5 3 H15 L19 7 V21 H5 Z M15 3 V7 H19 M7.5 17.5 L10.5 12 L13 15.2 L14.5 13.5 L16.8 17.5 Z",
]

/// 道具のアイコンの線画
struct ToolIcon: Shape {
    let id: String
    /// ICONS の文字を先頭から読み、線に直す
    func path(in rect: CGRect) -> Path {
        var p = Path()
        let k = min(rect.width, rect.height) / 24
        var at = CGPoint.zero
        var words = (ICONS[id] ?? "").split(separator: " ").map(String.init)[...]
        /// 文字の付いた数値も読む（例：「M12」）
        func number() -> CGFloat { CGFloat(Double(words.popFirst() ?? "") ?? 0) }
        func scaled(_ q: CGPoint) -> CGPoint { CGPoint(x: rect.minX + q.x * k, y: rect.minY + q.y * k) }
        while let w = words.popFirst() {
            if w.count > 1 { words.insert(String(w.dropFirst()), at: words.startIndex) }
            switch w.first {
            case "M": at = CGPoint(x: number(), y: number()); p.move(to: scaled(at))
            case "L": at = CGPoint(x: number(), y: number()); p.addLine(to: scaled(at))
            case "H": at.x = number(); p.addLine(to: scaled(at))
            case "V": at.y = number(); p.addLine(to: scaled(at))
            case "Q":
                let c = CGPoint(x: number(), y: number())
                at = CGPoint(x: number(), y: number())
                p.addQuadCurve(to: scaled(at), control: scaled(c))
            case "Z": p.closeSubpath()
            default: break
            }
        }
        return p
    }
}
