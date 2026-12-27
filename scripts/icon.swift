// アプリのアイコンを描く。使い方：swift scripts/icon.swift scripts/LightBIM.icns
// 床を柱で支えた、段のある高層ビルの骨組みを、斜め上から平行投影で見た図。いちばん上の床だけを木の色にする。
import AppKit

let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "scripts/LightBIM.icns"
func color(_ r: Double, _ g: Double, _ b: Double) -> CGColor { CGColor(srgbRed: r / 255, green: g / 255, blue: b / 255, alpha: 1) }
let paper = color(247, 246, 243), wood = [color(205, 148, 88), color(168, 112, 60), color(140, 90, 46)]
let ink = [color(58, 62, 68), color(24, 26, 29), color(38, 41, 46)]

func draw(_ px: Int) -> CGImage {
    let c = CGContext(data: nil, width: px, height: px, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    c.scaleBy(x: CGFloat(px) / 1024, y: CGFloat(px) / 1024)
    // 台紙：macOS の標準の大きさ（1024 のうち 824）と角の丸み
    let base = CGPath(roundedRect: CGRect(x: 100, y: 100, width: 824, height: 824), cornerWidth: 186, cornerHeight: 186, transform: nil)
    c.saveGState()
    c.setShadow(offset: CGSize(width: 0, height: -10 * Double(px) / 1024), blur: 22 * CGFloat(px) / 1024, color: CGColor(gray: 0, alpha: 0.28))
    c.addPath(base); c.setFillColor(paper); c.fillPath()
    c.restoreGState()

    // 小さい大きさでは、柱を太くして階を減らし、線が重なって見えなくなるのを防ぐ
    let small = px <= 32
    let floors = small ? 4 : 6
    let (rise, thick, post) = small ? (0.92, 0.34, 0.26) : (0.60, 0.15, 0.13)
    let unit = small ? 176.0 : 170.0
    let high = Double(floors - 1) * rise + thick
    // 平行投影：x は右奥、y は左奥、z は上
    func at(_ x: Double, _ y: Double, _ z: Double) -> CGPoint {
        CGPoint(x: 512 + (x - y) * unit * 0.866 * 0.82, y: 512 + ((x + y - 2) * 0.5 * 0.82 + z - high / 2 + 0.0) * unit * 0.9)
    }
    func face(_ p: [CGPoint], _ k: CGColor) {
        c.addLines(between: p); c.closePath(); c.setFillColor(k); c.fillPath()
    }
    func box(_ a: (Double, Double, Double), _ b: (Double, Double, Double), _ k: [CGColor]) {
        face([at(a.0, a.1, b.2), at(b.0, a.1, b.2), at(b.0, b.1, b.2), at(a.0, b.1, b.2)], k[0])
        face([at(a.0, a.1, a.2), at(b.0, a.1, a.2), at(b.0, a.1, b.2), at(a.0, a.1, b.2)], k[1])
        face([at(a.0, a.1, a.2), at(a.0, b.1, a.2), at(a.0, b.1, b.2), at(a.0, a.1, b.2)], k[2])
    }
    for i in 0..<floors {
        let z = Double(i) * rise
        // 上の階は、手前の右側を引っ込めて段にする
        let low = floors / 2
        let w = i >= low ? 1.15 : 2.0
        box((2 - w, 0, z), (2, 2, z + thick), i == floors - 1 ? wood : ink)
        if i == low - 1 {
            // 段の上のテラス
            face([at(0, 0, z + thick), at(0.85, 0, z + thick), at(0.85, 2, z + thick), at(0, 2, z + thick)], wood[0])
        }
        if i < floors - 1 {
            let e = 0.10
            let l = 2 - (i + 1 >= low ? 1.15 : 2.0)
            for (x, y) in [(2 - e - post, 2 - e - post), (2 - e - post, e), (l + e, 2 - e - post), (l + e, e)] {
                box((x, y, z + thick), (x + post, y + post, z + rise), ink)
            }
        }
    }
    return c.makeImage()!
}

let dir = NSTemporaryDirectory() + "LightBIM-\(getpid()).iconset"
try! FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
for s in [16, 32, 128, 256, 512] {
    for k in [1, 2] {
        let data = NSBitmapImageRep(cgImage: draw(s * k)).representation(using: .png, properties: [:])!
        try! data.write(to: URL(fileURLWithPath: "\(dir)/icon_\(s)x\(s)\(k == 2 ? "@2x" : "").png"))
    }
}
let p = Process()
p.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
p.arguments = ["-c", "icns", dir, "-o", out]
try! p.run()
p.waitUntilExit()
try? FileManager.default.removeItem(atPath: dir)
exit(p.terminationStatus)
