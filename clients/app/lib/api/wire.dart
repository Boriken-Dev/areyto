// Guatiao's wire encoding, read and written in Dart with no library loaded: the native binding's copy on a VM, the
// WebAssembly binding's in a browser (the same code, exported by both).
export 'package:guatiao/ffi.dart' if (dart.library.js_interop) 'package:guatiao/wasm.dart' show dartToWire, wireToDart;
