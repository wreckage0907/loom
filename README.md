<p align="center">
  <img src="docs/images/banner.png" alt="loom: own your design systems, gate every artifact against them">
</p>

<p align="center">
  <img alt="Version 0.1.0" src="https://img.shields.io/badge/version-0.1.0-d97706?style=flat-square">
  <img alt="Rust 2021" src="https://img.shields.io/badge/Rust-2021-2c2a26?style=flat-square&logo=rust">
  <img alt="License MIT" src="https://img.shields.io/badge/license-MIT-green?style=flat-square">
</p>

<p align="center">
  <samp>
    A Rust CLI that keeps your design systems in one global store,<br>
    renders each as a style guide, and fails any artifact that strays off its tokens.
  </samp>
</p>

<p align="center">
  <img src="docs/images/style-guide.png" width="88%" alt="The rendered Frappe UI style guide: check PASS badge, token counts, dark toggle and the palette grid">
</p>

<samp>

> A loom weaves many threads into one fabric: many source systems, one canonical token set, one strict gate. The terminal is a switchboard, not a dashboard.

</samp>

<br>

# ⚙️ Installation

<table>
<tr>
<td width="50%" valign="top">

<samp>

**📝 Prerequisites**

1. **Rust** stable, with `cargo`
2. A browser, for style guides and galleries

<br>

**🔮 Optional**

- `agent-browser`: only for `loom extract <url>`

</samp>

</td>
<td width="50%" valign="top">

<samp>

**🪴 Usage**

1. Install the binary:

       cargo install --locked --git https://github.com/wreckage0907/loom

   or download a macOS (Apple silicon) build from [Releases](https://github.com/wreckage0907/loom/releases).

2. Give your agents the skill:

       git clone --depth 1 https://github.com/wreckage0907/loom
       cp -r loom/skills/loom ~/.agents/skills/

3. Check the setup:

       loom doctor

</samp>

</td>
</tr>
</table>

<br>

# ✨ Features

<table>
  <tr>
    <td width="50%" valign="top"><samp>
      <b>Extract from anything</b>
      <br><br>
      Live sites (rendered, light and dark), codebases, token files or a saved harvest become one canonical <code>tokens.css</code>. Re-extract later and <code>loom diff</code> shows what moved before anything is overwritten.
    </samp></td>
    <td width="50%" valign="top"><samp>
      <b>A style guide you can look at</b>
      <br><br>
      <code>loom open</code> renders the palette, type at real sizes, spacing, radii and components, with a light/dark toggle. The page gates itself and shows its own PASS/FAIL badge.
    </samp></td>
  </tr>
  <tr>
    <td width="50%" valign="top"><samp>
      <b>Real components, not lookalikes</b>
      <br><br>
      A system can ship recipes copied from its component library's source, built only from its tokens. Every new artboard starts with them, so a button is reused rather than redrawn.
    </samp></td>
    <td width="50%" valign="top"><samp>
      <b>A strict gate</b>
      <br><br>
      <code>loom check</code> traces every colour and length to a token, an alpha blend of one, or a declared gap with a visible legend entry. YAML Do/Don't rules run in the same pass; anything else exits 1.
    </samp></td>
  </tr>
  <tr>
    <td width="50%" valign="top"><samp>
      <b>Built for agents</b>
      <br><br>
      <code>loom context --json</code> hands over tokens, rules and recipes in one call. Every command takes <code>--json</code>, failures share one envelope, and exit codes 0–4 mean the same thing everywhere.
    </samp></td>
    <td width="50%" valign="top"><samp>
      <b>Zero repo pollution</b>
      <br><br>
      Systems, artifacts and project bindings live in <code>~/.loom/</code>. <code>loom use</code> binds a directory by path, so nothing is written into your repos.
    </samp></td>
  </tr>
</table>

<br>

# 📱 Preview

<table>
  <tr>
    <td width="33%"><img src="docs/images/components-light.png" alt="Text input recipe specimens in the light theme"></td>
    <td width="33%"><img src="docs/images/components-dark.png" alt="The same text input specimens in the dark theme"></td>
    <td width="33%"><img src="docs/images/gallery.png" alt="Gallery comparing Frappe UI and Penny side by side"></td>
  </tr>
  <tr>
    <td width="33%" align="center" valign="top"><samp>
      <b>Component recipes</b>
      <br><br>
      Every variant, size and state, with the real import beside it.
    </samp></td>
    <td width="33%" align="center" valign="top"><samp>
      <b>Dark theme</b>
      <br><br>
      The same specimens, flipped by the system's own dark tokens.
    </samp></td>
    <td width="33%" align="center" valign="top"><samp>
      <b>Gallery</b>
      <br><br>
      Candidate systems side by side; pick one and <code>loom use</code> it.
    </samp></td>
  </tr>
</table>

<br>

# 🚀 Getting started

<samp>

| | Step | What happens |
|---|---|---|
| **1** | `loom extract stripe.com --slug cand-a` | Harvests the rendered site into `~/.loom/systems/cand-a/`. |
| **2** | `loom gallery cand-a cand-b` | Opens the candidates side by side in the browser. |
| **3** | `loom use cand-b` | Binds the current directory to the winner. |
| **4** | `loom context --json` | Gives an agent the tokens, rules and component recipes. |
| **5** | `loom new artboard checkout --open` | Scaffolds `~/.loom/artifacts/artboard/checkout.html` with the recipes inlined. |
| **6** | `loom check artboard/checkout` | Gates the result; exit 0 means every value traces to the system. |

A colour that isn't in the system fails the gate, with the fix:

```sh
loom check card.html --system penny
```

```text
loom check · card.html · system penny
● FAIL  mode: strict
declarations: 3 · colors: 1 · lengths: 2 · rules: 1
violations (1):
  line 2 · color = #2b6cb0 — OFF-SYSTEM color  #2b6cb0 (line 2, color — #2b6cb0)
    fix: Use a color from tokens.css, express it as an alpha blend of an existing color, or declare a gap with a matching legend entry.
```

</samp>

<br>

# 📚 Docs

<samp>

| Guide | Covers |
|---|---|
| [How loom works](docs/overview.md) | The terminal, browser and agent faces; install details |
| [Commands](docs/commands.md) | Every subcommand and flag, and the extract → gallery → use flow |
| [Storage](docs/storage.md) | The `~/.loom/` layout and how a project finds its system |
| [Components](docs/components.md) | The recipe manifest, recipe CSS and specimen rules |
| [Rules and the gate](docs/rules.md) | YAML Do/Don't rules, `enforce` kinds, and what `loom check` checks |
| [Agent contract](docs/agent-contract.md) | Exit codes and the JSON error envelope |
| [Skills](docs/skills.md) | The agent skill that ships with loom |
| [Development](docs/development.md) | Building and testing; conventions in [AGENTS.md](AGENTS.md) |
| [Changelog](CHANGELOG.md) | What changed in each release |

</samp>

<br>

<hr>

<p align="center">
  <samp>
    MIT &middot; built in Rust
  </samp>
</p>
