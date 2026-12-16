// Photographie une page dans WKWebView, le moteur de l'app sur Mac (l'aperçu dans Chrome ne montre pas
// ses différences de rendu). Il faut le serveur de développement lancé.
//   swift scripts/webkit-shot.swift <url> <sortie.png> [largeur=1440] [hauteur=900] [light|dark] [js]
// Le script `js`, s'il y en a un, tourne dans la page avant la photo ; ce qu'il renvoie est affiché.
import AppKit
import WebKit

let args = CommandLine.arguments
guard args.count > 2, let url = URL(string: args[1]) else {
  print("usage : webkit-shot.swift <url> <sortie.png> [largeur] [hauteur] [light|dark] [js]")
  exit(2)
}
func arg(_ i: Int) -> String? { args.count > i ? args[i] : nil }
let frame = NSRect(x: 0, y: 0, width: arg(3).flatMap(Double.init) ?? 1440, height: arg(4).flatMap(Double.init) ?? 900)

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
app.appearance = NSAppearance(named: arg(5) == "dark" ? .darkAqua : .aqua)
let view = WKWebView(frame: frame)
let window = NSWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
window.contentView = view
view.load(URLRequest(url: url))

func shoot() {
  view.takeSnapshot(with: nil) { image, error in
    guard let data = image?.tiffRepresentation, let png = NSBitmapImageRep(data: data)?.representation(using: .png, properties: [:]) else {
      print("échec : \(String(describing: error))")
      exit(1)
    }
    do { try png.write(to: URL(fileURLWithPath: args[2])) } catch { print("échec : \(error)"); exit(1) }
    exit(0)
  }
}

/// Le temps que la scène de démo se joue.
DispatchQueue.main.asyncAfter(deadline: .now() + 7) {
  guard let js = arg(6) else { return shoot() }
  view.callAsyncJavaScript(js, arguments: [:], in: nil, in: .page) { result in
    print(result)
    DispatchQueue.main.asyncAfter(deadline: .now() + 1) { shoot() }
  }
}
app.run()
