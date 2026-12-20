# Phone-first game window and controls

Status: approved 2026-12-20 (A of the A → B → C order: controls, GPU drawing, phone launcher).

## Why

Android is the target; the desktop only simulates a phone. Today the game window
has dark panels on both sides with unlabeled colored circles. The user could not
tell what each button does. A tap moves exactly one step only if the controls
work like a phone emulator people know. The reference is JoiPlay.

## Goals

- **Phone-shaped window.** The game window opens as a phone in landscape: 915 x 412 logical px, 20:9. It stays resizable, and the aspect ratio is kept.
- **Canvas.** The canvas is the game height tall and at least 20:9 wide. The game is centered in it; the bars at the sides are black. One dp is `game height / 412` canvas pixels.
- **Translucent controls over the game, JoiPlay-style:**
  - **Joystick, bottom left.** The base has radius 64 dp and its center is 88 dp from the left and bottom edges. The knob has radius 28 dp and follows the finger, clamped to the base.
    - Dead zone: 30 % of the base radius.
    - Directions: 8, by 45° sectors.
    - The finger that grabs the joystick keeps it until lifted, even outside the base.
    - Grab zone: the left 40 % of the canvas, below the top bar (y > 64 dp).
  - **Action buttons, bottom right, labeled:**

    | Button | Action | Center | Radius |
    |---|---|---|---|
    | **A** | confirm | (w − 64 dp, h − 104 dp) | 34 dp |
    | **B** | cancel | (w − 140 dp, h − 56 dp) | 34 dp |
    | **⇧** | shift | (w − 140 dp, h − 152 dp) | 26 dp |

  - **Top bar, radius 22 dp, centers 36 dp from the top:**

    | Button | Action | Center x |
    |---|---|---|
    | **≡** | menu | 36 dp |
    | **👁** | show / hide controls | w − 36 dp |
    | **⏩** | fast forward while held, 3 ticks per tick | w − 92 dp |

  - **Style:** white fill at alpha 0.22 (0.5 while pressed), a white ring at alpha 0.6, and white labels.
    - A, B and ≡ are drawn with vector shapes; no font is needed.
    - ⇧, 👁 and ⏩ are vector icons.
- **Hidden controls.** Only a faint 👁 remains. Any other touch holds confirm.
- **Input.**
  - Multi-touch: each pointer id is tracked on its own, and the buttons of all pointers combine.
  - The desktop mouse is one pointer.
  - The keyboard still works and combines with touch.
- **Visual check.** `--snapshot-controls` saves a snapshot with the controls drawn.

## Non-goals

- Moving or resizing controls by the user.
- Haptics.
- A per-game layout.
- GPU drawing, which is plan B.
- The launcher, which is plan C.

## Approaches

1. **(chosen)** Overlay drawn with tiny-skia into the canvas, with pointer logic in a pure `Controls` state machine that can be tested without a window.
2. Draw the controls on the GPU now. Rejected: plan B moves all drawing to the GPU; doing it twice is waste.
3. Keep the side panels with labels added. Rejected: it does not look like a phone, and on a 20:9 phone the panels waste space anyway.

## Left to the builder

- Exact shading.
- The icon shapes.
- Names of private helpers.
