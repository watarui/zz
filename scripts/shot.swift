// macOS で、動いているアプリのウインドウをスクリーンショットに撮る（GUI の確認用）。
//
//   swiftc scripts/shot.swift -o target/shot
//   ./target/release/zz <ファイル> &
//   ./target/shot zz /tmp/zz.png
//
// 自分のプロセスが開いたウインドウ以外を撮るので、ターミナルに画面収録の権限がないと真っ黒になることがある。
import CoreGraphics
import Foundation

let arguments = CommandLine.arguments
guard arguments.count == 3 else {
    print("使い方: shot <プロセス名> <出力先.png>")
    exit(2)
}
let owner = arguments[1]
let output = arguments[2]
let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
guard let window = windows.first(where: {
    ($0[kCGWindowOwnerName as String] as? String) == owner && ($0[kCGWindowLayer as String] as? Int) == 0
}), let id = window[kCGWindowNumber as String] as? Int else {
    print("\(owner) のウインドウが見つかりません")
    exit(1)
}
let process = Process()
process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
process.arguments = ["-x", "-o", "-l\(id)", output]
try process.run()
process.waitUntilExit()
print(output)
