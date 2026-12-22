// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ZrigKit",
    platforms: [.iOS(.v17), .macOS(.v14)],
    products: [.library(name: "ZrigKit", targets: ["ZrigKit"])],
    targets: [
        .target(name: "ZrigKit"),
        .testTarget(name: "ZrigKitTests", dependencies: ["ZrigKit"]),
    ]
)
