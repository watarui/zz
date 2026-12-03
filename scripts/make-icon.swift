// アプリのアイコン（暗い角丸の四角に「zz」）を描き、iconset のフォルダに PNG を並べる。
// 使い方: swiftc scripts/make-icon.swift -o target/make-icon && target/make-icon <出力先.iconset>
import AppKit

func draw(size: Int) -> Data? {
    guard let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
    else { return nil }
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    let side = CGFloat(size)
    // macOS のアイコンの決まりに合わせて、周りに余白を取る
    let inset = side * 0.1
    let rect = NSRect(x: inset, y: inset, width: side - inset * 2, height: side - inset * 2)
    let radius = rect.width * 0.225
    let background = NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius)
    NSGradient(
        starting: NSColor(calibratedRed: 0.16, green: 0.17, blue: 0.20, alpha: 1),
        ending: NSColor(calibratedRed: 0.09, green: 0.10, blue: 0.12, alpha: 1)
    )?.draw(in: background, angle: -90)

    let font = NSFont.monospacedSystemFont(ofSize: rect.height * 0.42, weight: .bold)
    let attributes: [NSAttributedString.Key: Any] = [
        .font: font,
        .foregroundColor: NSColor(calibratedRed: 0.45, green: 0.72, blue: 1.0, alpha: 1),
    ]
    let text = NSAttributedString(string: "zz", attributes: attributes)
    let bounds = text.size()
    text.draw(at: NSPoint(x: rect.midX - bounds.width / 2, y: rect.midY - bounds.height / 2))
    NSGraphicsContext.restoreGraphicsState()
    return bitmap.representation(using: .png, properties: [:])
}

let arguments = CommandLine.arguments
guard arguments.count == 2 else {
    FileHandle.standardError.write("使い方: make-icon <出力先.iconset>\n".data(using: .utf8)!)
    exit(1)
}
let output = URL(fileURLWithPath: arguments[1])
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
for base in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let name = scale == 1 ? "icon_\(base)x\(base).png" : "icon_\(base)x\(base)@2x.png"
        guard let data = draw(size: base * scale) else { exit(1) }
        try data.write(to: output.appendingPathComponent(name))
    }
}
