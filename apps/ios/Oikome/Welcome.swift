// Copyright 2025 The Oikome Authors
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

import SwiftUI
import VisionKit
import AVFoundation

/// First launch: what this app is, then pairing with the computer by its code.
struct WelcomeFlow: View {
    @State private var path: [String] = []
    var body: some View {
        NavigationStack(path: $path) {
            WelcomeView { path.append("scan") }
                .navigationDestination(for: String.self) { _ in ScanView() }
        }
    }
}

struct WelcomeView: View {
    let scan: () -> Void
    @State private var showNoComputer = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ViewThatFits(in: .vertical) {
                promise(roomy: true)
                promise(roomy: false)
                ScrollView { promise(roomy: false) }
            }
            .frame(maxHeight: .infinity, alignment: .top)
            VStack(spacing: 16) {
                VStack(alignment: .leading, spacing: 12) {
                    step("1", t("ios.stepOpen"))
                    Hairline(color: Ink.line2)
                    step("2", t("ios.stepScan"))
                }
                .padding(16).inkCard()
                Button(action: scan) {
                    Label(t("ios.scanCode"), systemImage: "qrcode.viewfinder")
                        .font(.oTitle).foregroundStyle(Ink.paper)
                        .frame(maxWidth: .infinity).frame(height: 52)
                        .background(Ink.ink, in: RoundedRectangle(cornerRadius: Ink.card, style: .continuous))
                }
                .buttonStyle(CardPress())
                .accessibilityIdentifier("scan")
                Button(t("ios.noComputer")) { showNoComputer = true }
                    .font(.oSub).foregroundStyle(Ink.ink2).frame(minHeight: 44)
            }
            .padding(.horizontal, 20).padding(.bottom, 4)
        }
        .background(Ink.paper)
        .toolbar(.hidden, for: .navigationBar)
        .sheet(isPresented: $showNoComputer) {
            VStack(alignment: .leading, spacing: 12) {
                Text(t("ios.startOnComputer")).font(.oHeading)
                Sentence(t("ios.startOnComputerBody"), color: Ink.ink).font(.oBody).lineSpacing(4)
                Spacer()
            }
            .padding(24).frame(maxWidth: .infinity, alignment: .leading).background(Ink.paper)
            .presentationDetents([.height(240)])
        }
    }

    /// What the app is, closer together where a language or large words need the room.
    private func promise(roomy: Bool) -> some View {
        VStack(alignment: .leading, spacing: roomy ? 40 : 28) {
            VStack(alignment: .leading, spacing: 8) {
                Image("AppMark").resizable().frame(width: 64, height: 64)
                    .clipShape(RoundedRectangle(cornerRadius: Ink.card, style: .continuous)).padding(.bottom, 12)
                Text("Oikome").font(.oDisplay).tracking(-0.7).foregroundStyle(Ink.ink)
                Sentence(t("mobile.welcomeBody")).font(.oBody)
            }
            VStack(alignment: .leading, spacing: roomy ? 24 : 16) {
                point("home", t("ios.pointStays"), t("ios.pointStaysBody"))
                point("grid", t("ios.pointHome"), t("ios.pointHomeBody"))
                point("lock", t("ios.viewOnly"), t("ios.pointViewOnlyBody"))
            }
        }
        .padding(.horizontal, 20).padding(.top, roomy ? 40 : 12).padding(.bottom, roomy ? 24 : 16)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func point(_ glyph: String, _ title: String, _ text: String) -> some View {
        HStack(alignment: .top, spacing: 16) {
            Glyph(glyph, size: 22).foregroundStyle(Ink.ink).frame(width: 28)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.oTitle)
                Sentence(text).font(.oSub)
            }
        }
    }

    private func step(_ n: String, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(n).font(.oSmall).frame(width: 24, height: 24).overlay(Circle().strokeBorder(Ink.ink, lineWidth: 1))
            Sentence(text, color: Ink.ink).font(.oSub)
        }
    }
}

/// The camera reads the code; the data center it names is shown before anything is paired.
struct ScanView: View {
    @Environment(Store.self) private var store
    @State private var allowed: Bool?
    @State private var code: String?
    @State private var home: String?
    @State private var failure: Failure?
    @State private var pairing = false
    @State private var pasted = ""

    var body: some View {
        VStack(spacing: 24) {
            Spacer()
            ZStack {
                RoundedRectangle(cornerRadius: Ink.cover, style: .continuous).fill(Color.black.opacity(0.9))
                if allowed == true, DataScannerViewController.isSupported, home == nil {
                    QRScanner { found in Task { await read(found) } }
                        .clipShape(RoundedRectangle(cornerRadius: Ink.cover, style: .continuous))
                }
                Corners().stroke(Color.white, style: StrokeStyle(lineWidth: 3, lineCap: .round)).padding(40)
                if allowed == false {
                    Text(t("ios.cameraOff")).multilineTextAlignment(.center).font(.oSub).foregroundStyle(.white).padding(24)
                } else if !DataScannerViewController.isSupported {
                    Text(t("ios.noCamera")).font(.oSmall).foregroundStyle(.white.opacity(0.6))
                        .frame(maxHeight: .infinity, alignment: .bottom).padding(.bottom, 16)
                }
            }
            .frame(width: 300, height: 300)
            Text(t("mobile.scan")).font(.oTitle)
            if let failure { Unreachable(failure: failure) }
            Spacer()
            if store.status.debug {
                VStack(alignment: .leading, spacing: 8) {
                    Text(t("mobile.debugLabel")).font(.oSmall).foregroundStyle(Ink.ink2)
                    HStack {
                        TextField("", text: $pasted).textFieldStyle(.roundedBorder).autocorrectionDisabled()
                            .textInputAutocapitalization(.never)
                        Button(t("mobile.debugRead")) { Task { await read(pasted) } }.disabled(pasted.isEmpty)
                    }
                }
                .padding(.horizontal, 24).padding(.bottom, 20)
            }
        }
        .frame(maxWidth: .infinity)
        .background(Ink.paper)
        .navigationTitle(t("ios.scan")).navigationBarTitleDisplayMode(.inline)
        .task { allowed = await AVCaptureDevice.requestAccess(for: .video) }
        .sheet(isPresented: Binding(get: { home != nil }, set: { if !$0 { home = nil; code = nil } })) {
            VStack(alignment: .leading, spacing: 16) {
                Glyph("computer", size: 36)
                Text(t("mobile.connectConfirm", home ?? "")).font(.oHeading)
                Sentence(t("ios.pairBody", home ?? ""), color: Ink.ink).font(.oBody).lineSpacing(4)
                Spacer()
                Button { Task { await pair() } } label: {
                    Group { if pairing { ProgressView().tint(Ink.paper) } else { Text(t("mobile.connect")) } }
                        .font(.oTitle).foregroundStyle(Ink.paper)
                        .frame(maxWidth: .infinity).frame(height: 52)
                        .background(Ink.ink, in: RoundedRectangle(cornerRadius: Ink.card, style: .continuous))
                }
                .buttonStyle(CardPress()).disabled(pairing)
                Button(t("common.cancel")) { home = nil; code = nil }.font(.oTitle).foregroundStyle(Ink.ink).frame(maxWidth: .infinity, minHeight: 44)
            }
            .padding(24).background(Ink.paper)
            .presentationDetents([.height(400)])
            .interactiveDismissDisabled(pairing)
        }
    }

    private func read(_ qr: String) async {
        guard code == nil else { return }
        do {
            home = try await store.inspect(qr)
            code = qr
            failure = nil
        } catch let error as Failure { failure = error } catch {}
    }

    private func pair() async {
        guard let code else { return }
        pairing = true
        defer { pairing = false }
        do {
            try await store.pair(code)
            home = nil
        } catch let error as Failure {
            failure = error; home = nil; self.code = nil
        } catch {}
    }
}

/// The camera, reading QR codes only.
struct QRScanner: UIViewControllerRepresentable {
    let found: (String) -> Void
    func makeCoordinator() -> Delegate { Delegate(found: found) }
    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(recognizedDataTypes: [.barcode(symbologies: [.qr])], qualityLevel: .balanced,
                                                isHighlightingEnabled: false)
        scanner.delegate = context.coordinator
        try? scanner.startScanning()
        return scanner
    }
    func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {}
    static func dismantleUIViewController(_ scanner: DataScannerViewController, coordinator: Delegate) { scanner.stopScanning() }

    final class Delegate: NSObject, DataScannerViewControllerDelegate {
        let found: (String) -> Void
        init(found: @escaping (String) -> Void) { self.found = found }
        func dataScanner(_ scanner: DataScannerViewController, didAdd items: [RecognizedItem], allItems: [RecognizedItem]) {
            for case .barcode(let code) in items { if let text = code.payloadStringValue { found(text); return } }
        }
    }
}
struct Corners: Shape {
    func path(in r: CGRect) -> Path {
        var p = Path()
        let l: CGFloat = 34
        for (x, y, dx, dy) in [(r.minX, r.minY, 1.0, 1.0), (r.maxX, r.minY, -1.0, 1.0), (r.minX, r.maxY, 1.0, -1.0), (r.maxX, r.maxY, -1.0, -1.0)] {
            p.move(to: CGPoint(x: x, y: y + dy * l)); p.addLine(to: CGPoint(x: x, y: y)); p.addLine(to: CGPoint(x: x + dx * l, y: y))
        }
        return p
    }
}
