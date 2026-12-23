// swift-tools-version:6.0

import PackageDescription

// The build script names the folder of the Tauri crate's Swift library.
let tauri = Context.environment["DEP_TAURI_IOS_LIBRARY_PATH"] ?? ""

let package = Package(
  name: "chord-system",
  platforms: [.iOS(.v18)],
  products: [
    .library(name: "chord-system", type: .static, targets: ["chord-system"])
  ],
  dependencies: [.package(name: "Tauri", path: tauri)],
  targets: [
    .target(
      name: "chord-system",
      dependencies: [.product(name: "Tauri", package: "Tauri")],
      path: "Sources")
  ],
  swiftLanguageModes: [.v5]
)
