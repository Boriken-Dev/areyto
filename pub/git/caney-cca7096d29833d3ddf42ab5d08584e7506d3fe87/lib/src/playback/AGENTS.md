# A player's picture in any window

## Playback

`package:caney/playback.dart` (also in `caney.dart`): where a player's picture shows, in whichever window. The app owns the player (its
address, sound, position, bars, captions); caney owns only where the picture is, and picks no player package.

```dart
sealed class PlayerPicture {}
final class ElementPicture extends PlayerPicture { const ElementPicture(Object element); }    // a web.HTMLMediaElement of the page's document
final class TexturePicture extends PlayerPicture { const TexturePicture(ValueListenable<TextureFrame?> frame); }
final class TextureFrame { const TextureFrame({required int id, required Size size, int quarterTurns = 0}); }   // == by all three
final class WidgetPicture extends PlayerPicture { const WidgetPicture(Widget widget, {required ValueListenable<Size?> size}); }

typedef PictureResume = Future<void> Function(PictureRestart restart);
final class PictureHost {                         // one per player, held as long as the player
  PictureHost(PlayerPicture picture, {PictureResume? resume});
  ValueListenable<PictureMove> get move;          // what showing it in another window does now
  void dispose();                                 // twice does nothing
}
class PictureSurface extends StatefulWidget {
  const PictureSurface({required PictureHost? host, BoxFit fit = BoxFit.contain, bool takesPointer = false, Widget? placeholder});
}
final class PictureRestart { const PictureRestart({required Duration at, required bool playing}); }   // == by both
enum PictureMove { continuous, restarts }
```

- **A texture shows in every surface at once,** in every view of the engine: a `Texture` in the `fit`, turned clockwise by `quarterTurns`
  (the fit keeps the turned aspect), what lies past the box cut. Null shows the placeholder. Nothing is kept by id: id, size and turns may
  change while it plays. `move` is always `continuous`.
- **A widget is in one place,** by the element's rule below: the newest surface of its host that is in the tree with its tickers on shows it.
  `WidgetPicture` is for a player that gives neither an element nor a texture, only a widget (on Android a platform view over a `SurfaceView`,
  for a television where a texture shows the decoder's buffer wrongly). It takes any widget. `move` is `continuous`, with the exceptions
  below. Tried in widget tests and in one app on Android; in no web or desktop app, and a platform view was not moved between two windows.
  - **It moves with its State:** the widget is under a `GlobalKey` of the host's, so its State, and the native view of a platform view in it,
    are the same after a move between two surfaces that are both in the tree (one that comes, one that hides or shows again, one moved with a
    `GlobalKey`), and to a surface built in place of the one that goes (a `Row` that becomes a `Column`). Where a surface moves in the build
    of a frame, the old place draws the widget for that frame and the new one from the next. Two orders of building make it anew all the
    same: when the newest surface is given another host, the older one keeps the State only if it is built after it; and a newer surface
    that lives for one frame costs the State.
  - **A surface that leaves the tree takes the widget with it,** unless the surface shown next is built in that same frame after it has gone:
    the next one to show it builds it anew. So it is for a lazy list's surface scrolled far out, a surface that goes with nothing in its
    place, and one whose successor is built before it has gone (the picture moved to an earlier child of a `Column`). So the player is held
    outside the widget, and the widget gives it its surface again each time its view is made.
  - **Before removing the surface that shows it,** turn that surface's tickers off (`TickerMode`) a frame before: another surface of the host
    that counts takes the widget with its State. Closing a full-screen route is such a removal: turn its surface's tickers off, then pop. The
    page's surface counts again only as the pop starts, so the pop needs a transition; one without builds the widget anew.
  - **Shown nowhere** (every surface's tickers off) the widget stays in the tree, in the surface that had it, not painted, not hit and without
    the focus or the keys: its State and view live, and what draws on a thread of its own draws on. Pausing the player is the app's.
  - **Fit:** the widget is laid out at the size the `fit` gives the aspect of `size`, centred and cut at the box; it is never scaled by a
    transform. `none` and `scaleDown` read `size` as logical pixels. A null or empty size: the widget fills the box, under the placeholder.
  - **Pointer and focus:** with `takesPointer` false the widget is a picture: it gets no pointer and takes no focus (Tab and a remote's arrows
    do not land on it). A gesture detector around the surface gets every tap on the picture, and those in the bars beside it only with
    `behavior: HitTestBehavior.opaque`, as with a texture. True, the widget gets the pointer and can have the focus.
  - **`dispose`** takes the widget out of the tree; every surface shows its placeholder.
  - **On Android** (Waydroid, Android 13, a `SurfaceView` in a platform view) the native view was kept in each move above and under a dialog, a
    menu, a clip, a rotation and a trip to the background, with `initAndroidView` (a virtual display for a `SurfaceView`),
    `initSurfaceAndroidView` (hybrid composition) and `initExpensiveAndroidView`. Where the surface left the tree with none built in its
    place it was made anew, with no picture for 0.4 to 0.7 s. The view's Android surface is destroyed in the background and made again on return, but in a virtual display only
    on return: pause a player by the app's lifecycle, not by `surfaceDestroyed`. `tool/android_test/MEASURED.md`.
- **An element is in one place:** the newest `PictureSurface` of its host that is in the tree with its tickers on (a `KeptAlive` that hides
  one, a closed shell panel, turns them off) shows it; an older one shows its placeholder and has it again when the newer goes or hides. A
  surface moved with a `GlobalKey` (a shell panel out to a window) keeps its place in that order. The rebuild that follows a change made
  while another surface leaves the tree waits for the end of that frame.
- **With no surface the element waits in the page,** in a holder of the page's own document (`data-caney="picture-holder"`): 1 by 1 pixel at
  opacity 0, `aria-hidden`, `inert`, no pointer, not `display:none`. It plays on there, sound and captured stream alike. The host takes the
  element into the holder when it is made.
- **In the page's own document** the element itself is put in the surface's `<div>` (each surface's platform view is a `<div>` of its own;
  the element is never a platform view's own node), with `display:block`, `width` and `height` 100%, `object-fit` and `pointer-events` set
  inline over the app's own styles.
- **In another window,** by what the browser does to an element another document adopts, asked once per page: a silent WAV of 64 samples
  made in memory is loaded into an `<audio>` and adopted by an inert document; a browser that sets its `readyState` back to `HAVE_NOTHING`
  there reloads on a move (Chrome 159, Edge 159), one that keeps it does not (Firefox 162). Until it answers (a few milliseconds) the element
  waits in the holder.
  - Where a move would reload and the element can be captured: it stays in the page and the window's surface shows `captureStream()` in a
    `<video>` of the window's own document, made once the `<div>` is there, `muted` always (the sound is heard once, from the element),
    `data-caney="picture-copy"`. One stream per host, made when a window first shows the element and stopped by `dispose`, not when the
    window closes; nothing of the app's player is stopped. Chrome 159 and Edge 159 give every stream ever captured from an element new live
    tracks at each new source, so a stream caney is done with has them stopped as they come. A captured stream gains tracks as the source changes and Chrome 159 keeps the old ones `live` beside them with
    no frames, so the copy shows the stream's newest video track, given again on `addtrack`, `removetrack` and `loadedmetadata`.
  - Where a move does not reload (Firefox), and where there is no `captureStream`: the element itself moves into the window's document and
    back. `move` stays `continuous`.
  - Where a move would reload and `captureStream()` throws (protected content, a cross-origin source without CORS): the element is moved and
    the browser loads it again from the start. `move` is `restarts` for it. Capability is asked again by calling `captureStream()` (and
    stopping what it gives) at `loadedmetadata`, `encrypted`, and an `emptied` that is not a reload of caney's own move. Before such a move
    caney notes `currentTime` and `!paused`; a move is taken to have reloaded the element when its `readyState` drops from `HAVE_METADATA`
    or more to `HAVE_NOTHING` in the move itself. At the next `loadedmetadata` or `error`, once a move, `resume` is called with them: the
    app seeks, plays, or sets a new address (one with a ticket may have run out). When the app gave the element another source before then
    (its `currentSrc` is another), the noted place is dropped and nothing is called. With no `resume`, caney seeks and plays (only when it was
    playing) once metadata has arrived, and does nothing on an error. An error `resume` throws goes to `FlutterError.reportError`.
- **A window that closes,** by the person or the app: the window's own `pagehide` takes the element back into the page's holder before
  its document goes (and the surface's going would too); a document that said `pagehide`, or whose window is closed, is never used again.
  In Firefox the element plays on through it.
- **Fit:** `object-fit` for `contain`, `cover`, `fill`, `none` and `scaleDown` (`scale-down`); `fitWidth` and `fitHeight` are `contain` or
  `cover`, whichever matches the width or the height for `videoWidth` and `videoHeight` and the surface's size, taken again at the
  element's `resize`; `contain` until the size is known.
- **Pointer:** with `takesPointer` false the `<div>` and the video have `pointer-events:none` and the platform view is transparent to Flutter's
  hit test: Flutter widgets drawn over the picture and a gesture detector around the surface get every tap. True gives the element the
  pointer (`pointer-events:auto`, an opaque platform view).
- **`dispose`** takes the element out of caney's nodes, back before the node it was before in its first parent when that is still in a
  document (else out of any document, where a browser pauses it), and gives it back the `style` attribute it had, or none. Every surface
  shows its placeholder. A null host shows the placeholder too.
- **Off the web** an `ElementPicture` shows the placeholder and `move` is `continuous`. No file a desktop build reaches imports
  `package:web` (`test/playback_test.dart`).
- **Captions** of a `<track>` are drawn over the element by the browser and are not in its frames: in headless Chrome 159 a showing cue's
  text was on the page's screenshot and in neither the element's frames drawn on a canvas nor the frames of a copy of its captured stream.
  They are the app's to draw over the surface, from the track's cues.
- **Autoplay.** A `play()` is the browser's to allow in the document the element is in: Firefox 162 refused one made from the page's click
  for an element moved to a window's document (a click in that window is allowed), and an element Chromium reloaded in a window may be
  refused a `play()` the window's document has no click for.
- **Cost.** From the first window that shows a copy until `dispose`, Chromium copies every frame into the captured stream. In headless Chrome 159 and Edge 159, for a film drawn
  at 60 frames a second, the copy in the window presented 49.5 to 53.5 frames a second and the element in the page 40.5 to 48 (counted with
  `requestVideoFrameCallback` over 2 s); headless presents frames at its own pace, so this says nothing of a screen's.
- What was measured, and where: `tool/browser_test/MEASURED.md`, "Playback".
