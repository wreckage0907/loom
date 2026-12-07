# Design-system extraction recipes

Goal: turn a codebase's visual DNA into **named data with exact values**.
Never invent a value; if a value can't be resolved, record it in
the system's `loom.yaml` provenance as unresolved rather than guessing. Extraction quality
decides everything downstream — a screenshot shows a color, a token file
says *which* color, *by name*, *with its exact value*.

## General method

1. Find the **theme entry point** — where colors, type, and shapes are
   declared as constants/objects. Search for: `Color(`, `ColorScheme`,
   `lightColorScheme`, `ThemeData`, `TextStyle`, `Colors.` in Flutter/Compose;
   `:root`, `--`, `@theme`, `theme(` in CSS/Tailwind.
2. Follow the **semantic mapping** — theme layers (Material 3, ThemeData)
   map raw constants to roles (`primary`, `background`, `secondaryContainer`).
   Record both the raw constant and the role it plays.
3. The **de-facto scale beats the declared scale.** Grep actual usage:
   `grep -rhoE "[0-9]+\.dp" | sort | uniq -c | sort -rn` (Compose),
   `.sp` for type, `p-[0-9]+` / `px-[0-9]+` (Tailwind), `padding|margin|gap`
   values (CSS). If the code uses 3, 5, 6, 10, 12, 15, 16 dp, the spacing
   scale *is* those values — write them down as data or the next model
   invents its own.
4. **Component inventory from real components**, not pictures: shared/
   reusable composables/widgets/classes, their styling parameters, and the
   screens that use them.
5. Note motion (durations/easings) and elevation/shadow conventions if any.

## Kotlin / Jetpack Compose

- Colors: `object PennyColors { const val TEXT = 0xFF35333A ... }` style
  constants (ARGB) or `Color(0xFF...)` in a Palette/Theme file. Convert
  ARGB → `#RRGGBB`.
- Theme: `lightColorScheme(primary=, onPrimary=, background=, onBackground=,
  surface=, onSurface=, secondaryContainer=, ...)` — these are the roles.
- Type: look for a `Typography(...)`; if absent (default Material), the type
  scale is whatever `.sp` sizes the screens actually use (grep `fontSize`).
  Record family as "platform default (Roboto/system)" — never a fancier one.
- Shapes: `RoundedCornerShape(20.dp)`, `CardDefaults.cardElevation(1.5.dp)`.
- Units: 1 dp ≈ 1 px in tokens (record the assumption in the provenance).

## Flutter / Dart

- `const Color(0xFF...)` in `consts/app_colours.dart`-style files;
  `ThemeData(colorScheme: ColorScheme.fromSeed / copyWith)` mapping.
- `TextStyle(fontSize:, fontWeight:)` — grep for a declared `TextTheme` first,
  fall back to observed usage.

## Tailwind / CSS

- `tailwind.config.js` `theme.extend` colors/spacing/fontSize; CSS custom
  properties in `:root` / `@theme`; check for token packages
  (`@mozilla-protocol/tokens`-style YAML/JSON — the best source there is).

## Naming scheme for tokens.css

```css
:root {
  --color-primary: #a35555;      /* role-named, value verbatim from source */
  --color-on-primary: #f9f5f2;
  --color-bg: #f9f5f2;
  --color-text: #35333a;
  --color-card: #e4c7c3;
  --type-body: 16px;             /* size; weight 400, line-height 1.5 */
  --type-title: 36px;            /* size; weight 700 */
  --space-1: 3px;  --space-2: 5px;  --space-3: 6px;  --space-4: 10px;
  --space-5: 12px; --space-6: 15px; --space-7: 16px;
  --radius-card: 20px;
  --elevation-card: 0 1px 2px rgba(53,51,58,.08);
}
```

Every token's value must be **usable CSS** — an artifact should be able
to write `font-size: var(--type-body)` and have it work. Never pack
several facts into one pseudo-value like `16px/1.5, 400` (invalid CSS,
so nothing can consume it); the size is the token's value, and weight /
line-height go in the trailing comment — or, if a consumer needs them
as data, into separate tokens (`--type-body-weight: 400`).

`tokens.json` mirrors this: `{"color": {"primary": "#a35555"}, "type": …}`.

## Gap rules (write these as rules in the system's `loom.yaml`)

For every system, decide and write down:

- **Missing component** (badge, step list…): the fallback recipe using only
  existing tokens, and the rule that it must be flagged as a gap invention.
- **Missing spacing step**: snap to nearest scale value, never invent one.
- **Missing color**: express as alpha/blend of an existing token, never a
  new hex.
- **Images/logos**: placeholder treatment (initial-in-rounded-box with
  `--color-primary`) until real assets are provided.
