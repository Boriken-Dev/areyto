// ignore_for_file: implementation_imports
import 'dart:ffi';
import 'dart:io' show Platform;
import 'dart:ui' show PlatformDispatcher;

import 'package:caney/src/windows/gtk_windows.dart';

/// The window titled [title], of the view [view], as the system has it.
abstract interface class LifeWindow {
  factory LifeWindow(String title, int view) =>
      Platform.isWindows ? _Win32(title) : _Gtk(view);

  /// Whether it is on the screen or among the running programs.
  bool get visible;

  /// Whether it is minimised; null where the system does not say.
  bool? get minimized;

  bool get maximized;

  /// Takes it from the running programs back to the screen, as the person does.
  void restore();

  /// Whether it has the keyboard.
  bool get inFront;

  /// Closes it as the person does.
  void close();
}

final class _Win32 implements LifeWindow {
  _Win32(String title) {
    final text = _alloc((title.length + 1) * 2);
    text.asTypedList(title.length + 1)
      ..setAll(0, title.codeUnits)
      ..[title.length] = 0;
    _window = _find(nullptr, text);
  }

  static final _user32 = DynamicLibrary.open('user32.dll');
  static final _alloc = DynamicLibrary.open('ole32.dll')
      .lookupFunction<
        Pointer<Uint16> Function(IntPtr),
        Pointer<Uint16> Function(int)
      >('CoTaskMemAlloc');
  static final _find = _user32
      .lookupFunction<
        IntPtr Function(Pointer<Uint16>, Pointer<Uint16>),
        int Function(Pointer<Uint16>, Pointer<Uint16>)
      >('FindWindowW');
  static final _visible = _user32
      .lookupFunction<Int32 Function(IntPtr), int Function(int)>(
        'IsWindowVisible',
      );
  static final _foreground = _user32
      .lookupFunction<IntPtr Function(), int Function()>('GetForegroundWindow');
  static final _iconic = _user32
      .lookupFunction<Int32 Function(IntPtr), int Function(int)>('IsIconic');
  static final _zoomed = _user32
      .lookupFunction<Int32 Function(IntPtr), int Function(int)>('IsZoomed');
  static final _showWindow = _user32
      .lookupFunction<Int32 Function(IntPtr, Int32), int Function(int, int)>(
        'ShowWindow',
      );
  static final _post = _user32
      .lookupFunction<
        Int32 Function(IntPtr, Uint32, IntPtr, IntPtr),
        int Function(int, int, int, int)
      >('PostMessageW');

  late final int _window;

  @override
  bool get visible => _visible(_window) != 0;

  @override
  bool get minimized => _iconic(_window) != 0;

  @override
  bool get maximized => _zoomed(_window) != 0;

  // SW_RESTORE.
  @override
  void restore() => _showWindow(_window, 9);

  @override
  bool get inFront => _foreground() == _window;

  @override
  void close() => _post(_window, 0x0010, 0, 0);
}

final class _Gtk implements LifeWindow {
  _Gtk(int view)
    : _window = _gtk.windowForView(
        PlatformDispatcher.instance.engineId!,
        view,
      )!;

  static final _gtk = GtkWindows.load()!;
  static final _close = DynamicLibrary.process()
      .lookupFunction<
        Void Function(Pointer<Void>),
        void Function(Pointer<Void>)
      >('gtk_window_close');

  final Pointer<Void> _window;

  @override
  bool get visible => _gtk.isVisible(_window);

  @override
  bool? get minimized => null;

  @override
  bool get maximized => throw UnsupportedError('Only asked on Windows.');

  @override
  void restore() => throw UnsupportedError('Only asked on Windows.');

  @override
  bool get inFront => _gtk.isActive(_window);

  @override
  void close() => _close(_window);
}
