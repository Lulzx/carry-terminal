// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "CarryMenu",
    platforms: [.macOS(.v14)],
    products: [.executable(name: "carry-menu", targets: ["CarryMenu"])],
    targets: [.executableTarget(name: "CarryMenu")]
)
