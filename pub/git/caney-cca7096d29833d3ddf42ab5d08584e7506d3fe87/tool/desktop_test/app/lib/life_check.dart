// An app that lives on with no window, on Windows and Linux: `CANEY_DESKTOP_LIFE` names a folder, and `life.txt` there says each point that
// held. The app is told that the person can get it back without its window, or cannot. It ends by `quitApp`. `CANEY_DESKTOP_LIFE_START` says how
// it starts: `window`, `none` (with no window), `early` (its window hidden before the first frame), `refused` (with its window; the app asks for
// its end, which is refused, and quits after that), or, on Windows, both out of reach, `kept` (with no window, and a place kept as maximised) and `away` (hidden before the first frame, which minimises it).
// On another system it says so and ends with exit code 3: it looks at the windows as Windows and GTK have them.
// ignore_for_file: implementation_imports
import 'dart:async';
import 'dart:io';
import 'dart:ui' show AppExitResponse, AppExitType;

import 'package:caney/caney.dart';
import 'package:caney/src/main_view.dart';
import 'package:caney/src/windows/app_life.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart' show ServicesBinding;
import 'package:flutter/widgets.dart';

import 'life_window.dart';

const lifeTitle = 'caney life main';

/// The main window of the start [how], and its places.
(MainWindow, WindowPlaces?) lifeMain(String folder, String how) {
  if (!Platform.isWindows && !Platform.isLinux) {
    const why = 'This check knows the windows of Windows and Linux alone.';
    stderr.writeln(why);
    File('$folder/life.txt').writeAsStringSync('FAIL: $why\n');
    exit(3);
  }
  if (how == 'early') appLife.reachable.value = true;
  final kept = how == 'kept';
  if (kept) {
    File('$folder/places.json').writeAsStringSync(
      '{"main":{"size":[600,450],"at":[80,80],"maximized":true},"windows":{}}',
    );
  }
  return (
    MainWindow(
      size: const Size(500, 400),
      title: lifeTitle,
      startShown: how != 'none' && how != 'kept',
      closing: MainClosing.hides,
      lastWork: () => _last(),
    ),
    kept ? WindowPlaces(fileLayoutStore('$folder/places.json')) : null,
  );
}

Widget lifeApp(String how) => Directionality(
  textDirection: TextDirection.ltr,
  child: Builder(
    builder: (context) {
      _windows = AppWindows.of(context);
      if (how == 'early' || how == 'away') _windows.main!.hide();
      return const ColoredBox(color: Color(0xFF204060));
    },
  ),
);

late AppWindows _windows;
late Future<void> Function() _last;

/// Runs from the start on, which was as [how] says.
Future<void> runLifeCheck(String folder, String how) async {
  final background = how != 'window';
  final said = File('$folder/life.txt')..writeAsStringSync('');
  void say(String point, bool held, [Object? more]) => said.writeAsStringSync(
    '${held ? 'ok' : 'FAIL'}: $point${more == null ? '' : ' ($more)'}\n',
    mode: FileMode.append,
    flush: true,
  );
  Future<void> wait([int ms = 900]) =>
      Future<void>.delayed(Duration(milliseconds: ms));

  var ran = 0;
  _last = () async {
    ran++;
    await wait(1200);
    say('the app\'s last work was waited for, once', ran == 1);
  };
  if (how == 'away') {
    await SchedulerBinding.instance.endOfFrame;
    final native = LifeWindow(lifeTitle, dartMainView!);
    var seen = 0;
    final since = Stopwatch()..start();
    while (since.elapsedMilliseconds < 2500) {
      if (native.visible && !native.minimized!) seen++;
      await wait(5);
    }
    say(
      'hidden before its first frame and out of reach, it is minimised and was never on the screen',
      seen == 0 && native.visible && native.minimized!,
      'seen: $seen',
    );
    _windows.main!.show();
    await wait();
    say('and shown', native.visible && !native.minimized!);
    say('the end: the app quits now', true);
    await quitApp();
    return;
  }
  if (how == 'refused') {
    await wait(1500);
    var refuses = true, asked = 0;
    AppLifecycleListener(
      onExitRequested: () async {
        asked++;
        return refuses ? AppExitResponse.cancel : AppExitResponse.exit;
      },
    );
    for (var i = 1; i <= 2; i++) {
      final answer = await ServicesBinding.instance
          .exitApplication(AppExitType.cancelable)
          .then((it) => it.name, onError: (Object error) => '$error');
      await wait(500);
      // Linux's engine takes one such call in the life of an app.
      say(
        'asked to end, $i: a refusal keeps the app, and nobody is asked twice',
        ran == 0 && asked <= i && (i == 2 || answer == 'cancel'),
        '$answer, asked: $asked',
      );
    }
    refuses = false;
    say('the end: the app quits now', true);
    // Windows answers a moment before the process is gone.
    unawaited(
      quitApp().then(
        (ends) => ends ? null : say('quitApp ends the app', false),
        onError: (Object error) => say('quitApp ends the app', false, error),
      ),
    );
    await wait(5000);
    return say('the app ended before this line', false);
  }
  if (how != 'kept') appLife.reachable.value = true;
  await wait(background ? 2500 : 1500);
  final main = _windows.main!;
  final native = LifeWindow(lifeTitle, dartMainView!);
  if (how == 'kept') {
    say('started with no window', !native.visible && !main.shown.value);
    await wait(9500);
    say(
      'out of reach it is minimised, and not put on the screen by its place',
      native.minimized! && !native.maximized && main.shown.value,
    );
    native.restore();
    await wait();
    say(
      'and maximised as the person takes it back',
      native.maximized && !native.minimized!,
    );
    say('the end: the app quits now', true);
    await quitApp();
    return;
  }
  if (background) {
    say('started with no window', !native.visible && !main.shown.value);
  } else {
    say('started with its window', native.visible);
    native.close();
    await wait();
    say(
      'closed by the person it is hidden, and the app goes on',
      !native.visible && !main.shown.value,
    );
  }
  say('nobody is said to look at the app', !_windows.attended.value);
  var frames = 0;
  final timer = Timer.periodic(const Duration(milliseconds: 50), (_) {
    SchedulerBinding.instance
      ..addPostFrameCallback((_) => frames++)
      ..scheduleFrame();
  });
  await wait(1000);
  timer.cancel();
  say('it still draws while it is hidden', frames > 5, frames);

  for (var i = 1; i <= 3; i++) {
    main.show();
    await wait(400);
    final there = native.visible;
    main.hide();
    await wait(400);
    say('shown and hidden, $i', there && !native.visible);
  }
  final since = Stopwatch()..start();
  final front = await main.raise();
  final took = since.elapsedMilliseconds;
  await wait(300);
  say(
    'raised: it is there, and in front as the answer says',
    native.visible && front == native.inFront,
    'in front: $front, after $took ms',
  );

  main.hide();
  await wait(300);
  appLife.reachable.value = false;
  await wait(600);
  say(
    'out of reach, the window is there again, minimised',
    native.visible && (native.minimized ?? true),
  );
  main.show();
  await wait(600);
  say('and shown', native.visible && !(native.minimized ?? false));
  main.hide();
  await wait(600);
  say(
    'out of reach it is minimised and not hidden',
    native.visible && main.shown.value && (native.minimized ?? true),
  );

  say('the end: the app quits now', true);
  unawaited(quitApp());
  unawaited(quitApp());
  await wait(9000);
  say('the app ended before this line', false);
}
