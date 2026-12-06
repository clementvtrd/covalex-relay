# <img src="assets/covalex-relay-logo.png" alt="" width="48" valign="middle"> Covalex Relay

A Windows overlay for Star Citizen's Covalex hauling contracts. It reads mission markers from Game.log and shows pickups and deliveries by contract, with location names when the log provides enough information. The overlay shows the markers it has seen, so some objectives may be missing.

## About this project

- **Independence and compatibility.** Covalex Relay is an independent project with no affiliation with Roberts Space Industries. An update to Star Citizen or Covalex Relay may interrupt operation.
- **Origin and language.** Covalex Relay was generated entirely by AI around the maintainer's personal use. The application's text is currently available only in French. This guide includes the French labels you will see in the overlay.

## Usage

### Start the overlay

1. Launch Star Citizen on Windows in windowed or borderless mode.
2. Download **covalex-relay-windows-x64.zip** from the GitHub Releases page, extract it to a writable folder, and open **covalex-relay.exe**. To build from source, see [Build and test](#build-and-test).
3. Select the **Game.log** from the installation you are playing, for example **X:\StarCitizen\LIVE\Game.log**. Canceling the file dialog closes the app.
4. Accept a Covalex hauling contract in the mobiGlas. **Objectifs** (Objectives) groups new pickups and deliveries by location. Relay learns location names from the existing log and displays markers received after it starts watching.

Hover over the toolbar icons to see their labels. Drag the Covalex Relay logo to move the window, or use the lower-right handle to resize it. Use **−** to minimize and **×** to close. The pin controls whether the window stays on top, which is enabled at launch. Pickups are shown in pale blue and deliveries in amber. Clicks in the transparent margins pass through to the game.

When the log records a contract ending, Relay removes that contract's objectives from the active views. Other contracts at the same pickup or delivery location stay in the route.

### Location and commodity names

Relay matches HUD objective notifications to markers using the mission and objective IDs. A direct notification takes precedence. Relay can also reuse a name at the same coordinates within the same zone and session. If the evidence conflicts, the overlay shows possible names. If a location cannot be identified, it displays **Lieu inconnu** (Unknown location).

The [built-in catalog](src/catalog.rs) includes six locations from the **Stanton1** contract group and matches them by exact marker coordinates. Relay can update an objective's location when a notification arrives after its marker.

Relay looks for **data/Localization/french_(france)/global.ini** relative to the selected log's directory. It uses the French in-game commodity name, such as **Quartz (Brut)**, when the contract template identifies a specific commodity. For mixed cargo or a missing localization file, it displays the template name.

When an English localization file is installed alongside the French file, Relay matches their commodity entries by game ID. This lets it resolve English labels from the log and OCR to their French equivalents. A small built-in table covers common English labels such as **Copper (Ore)** when the English file is unavailable.

### Route planning and cargo capacity

**Itinéraire** (Route) shows stops in their proposed order. Hover over a stop to preview its removal. Click it to mark its planned operations as done and recalculate the remaining route.

By default, the planner minimizes the number of stops while putting each contract's pickups before its deliveries. Overlapping contracts can require a return visit. Distance is outside the scope of the calculation.

Enter your ship's total capacity in **SCU max** and click the checkmark. The app saves the value in **.dev/soute-scu.txt**. Leave the field blank or enter zero to disable the limit. Check individual container sizes in the game.

With a capacity set, the route shows how much to load or unload at each stop and how much cargo remains aboard. A load can be split into whole-SCU trips. A mixed contract with a single pickup can be planned as one load when all delivery quantities are known and the whole load fits. Relay fills in missing quantities only when the other quantities determine them. Objectives that still need planning remain visible under **Objectifs à planifier**. Clicking a planned stop records only the SCU for that visit.

Contracts without a detected pickup or delivery stay pending. For unnamed locations, the planner groups matching coordinates within the same zone and session. Ambiguous locations stay separate. Routes with unidentified locations are marked as estimates. If the search reaches its computation limit, the proposed route may include extra stops.

### Compare with the mobiGlas

When Relay detects a Covalex contract acceptance in the log, it tries to read the visible title and objectives in the background. Matching results appear under **Comparer** (Compare). If the panel is missing, for example when accepting a shared contract invitation, or the capture cannot be tied to the contract, log tracking continues.

To rescan a contract, open it in the mobiGlas with **Objectifs principaux** (Main objectives) visible. Select the same contract under **Comparer** (Compare), then click the capture icon next to the contract list. The overlay briefly hides during capture. If Relay knows the contract title, it checks that title against the capture.

If direct capture has trouble finding the panel, select the objectives area with **Windows + Shift + S**, then click **Image copiée** (Clipboard image). Keep the game visible in windowed or borderless mode for direct capture.

Select the objective and check its current location, commodity name, and quantity against the OCR results. Select or enter the correct location and click **Confirmer le lieu** (Confirm location) to save the correction. If there are multiple pickups or deliveries, select the matching objective explicitly. **Retour** (Back) returns to the previous view.

Corrections are saved per objective in **.dev/lieux-confirmes.tsv**. The open overlay and route update automatically.

Relay uses OCR quantities for the current session when it can match the operation and location to a single objective. If you confirm a corrected location, Relay can also use its matching OCR quantity. Quantities recorded in the game log take precedence.

### Import a contract from the mobiGlas

If you started Relay after accepting a contract, open the contract in the mobiGlas and keep all **Objectifs principaux** visible. In **Comparer**, click the **+** icon to scan it. Review the title, pickups, deliveries, and quantities, then click the same icon again to confirm. The contract appears in **Objectifs** and **Itinéraire** for the current Relay session.

Import before picking up any cargo. OCR imports a single commodity and rejects deliveries that already show progress. With several pickup locations, Relay needs enough quantity information to calculate a capacity-limited route.

The contract list under **Comparer** also shows up to ten recent entries marked **Journal** from the selected log. Relay omits contracts already tracked and entries with a recorded terminal event, including completion or abandonment. Select an entry, verify that it is still active in the mobiGlas, and click **+** to add it using the objectives recorded in the log.

### Command line

Run these commands from the extracted release folder. For a local build, use **.\target\release\covalex-relay.exe**. Replace the example log path with your own.

```powershell
$journal = "X:\StarCitizen\LIVE\Game.log"
$relay = ".\covalex-relay.exe"
& $relay gui $journal
& $relay watch $journal
& $relay replay $journal
& $relay route $journal
```

| Command | Purpose |
| --- | --- |
| `gui` | Opens the overlay. Omit the path to use the Windows file picker. |
| `watch` | Prints new objectives to the console. Press Ctrl+C to stop. |
| `replay` | Reads a log or a copy in read-only mode and prints each objective once. |
| `route` | Plans a route from a saved log using the saved cargo capacity. |

**watch** starts at the end of an existing log and resumes from the beginning if the game replaces or resets it. **watch**, **replay**, and **route** require a log path.

### OCR from PowerShell

The script uses local Windows text recognition. It can read a saved image or compare the recognized text with a specific contract.

```powershell
powershell.exe -NoProfile -STA -File .\scripts\ocr-mobiglas.ps1 -Image "C:\Captures\contract.png"
powershell.exe -NoProfile -STA -File .\scripts\ocr-mobiglas.ps1 -CapturerJeu -Mission effc3eec -Journal "X:\StarCitizen\LIVE\Game.log"
```

Replace **effc3eec** with a unique prefix of the contract ID shown by **replay**. Add **-Appliquer** to review and confirm individual differences. Omit **-Mission** to print the recognized locations and quantities. Without **-Image** or **-CapturerJeu**, the script reads the clipboard. **-Crop x,y,width,height** limits recognition to a rectangle in pixels.

## Development

### Install the Rust toolchain

The project builds on Windows with stable Rust and Cargo. The local development toolchain uses **stable-x86_64-pc-windows-gnu**. Run the following in PowerShell from the repository root to configure the session.

```powershell
. .\scripts\rust-env.ps1
```

If Rust is missing from **.dev**, download and run the Windows x64 installer.

```powershell
$installer = Join-Path $env:TEMP 'rustup-init.exe'
curl.exe --fail --location "https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-gnu/rustup-init.exe" --output $installer
if ($LASTEXITCODE -eq 0) {
    & $installer -y --no-modify-path --default-host x86_64-pc-windows-gnu --default-toolchain stable --profile minimal
}
```

### Build and test

```powershell
cargo test
cargo build --release
cargo run -- gui
```

The build produces **target/release/covalex-relay.exe**. Keep the **scripts/** directory beside the executable in a release package so OCR can find it. Local builds find the scripts in the project directory.

To test in-game integration, start the overlay and select the log. Accept a contract with its objectives visible, then check the result in **Comparer**. Accept a shared contract with the mobiGlas closed and verify that tracking continues. Keep full game logs and local settings out of version control.

### Publish a release

[Release Please](.github/workflows/release-please.yml) opens a release PR from Conventional Commits such as `feat:` and `fix:` on the default branch. The PR updates Cargo's version and generates the changelog. Merging it creates the GitHub release and builds **covalex-relay-windows-x64.zip** from the release tag. Enable **Allow GitHub Actions to create and approve pull requests** in the repository's Actions settings so the workflow can create the PR.

The first automated release is configured for **v0.1.0**. If the branch history has no release-worthy commits yet, use a commit with the `Release-As: 0.1.0` footer to request that release.

For a manual release, create a tag on a commit containing the [Windows workflow](.github/workflows/release-windows.yml), then publish it on GitHub. Both workflows attach the archive after publication, so the repository must allow assets to be added to a published release.

### Source layout

| Path | Purpose |
| --- | --- |
| `src/parser.rs`, `src/replay.rs`, `src/watch.rs` | Marker parsing, log replay, and live tracking. |
| `src/places.rs`, `src/catalog.rs`, `src/resources.rs` | Location resolution and commodity names. |
| `src/route.rs`, `src/cargo.rs` | Route planning and cargo capacity constraints. |
| `src/gui.rs`, `src/gui/` | Win32 overlay and comparison UI. |
| `scripts/ocr-mobiglas.ps1`, `scripts/capture-star-citizen.ps1` | Screen capture and OCR. |
| `tests/` | Integration tests for replay, live tracking, and route planning. |

The interface embeds the **Rajdhani** typeface. [SIL Open Font License 1.1](assets/fonts/rajdhani/OFL.txt).

## Contributing

Bug reports, feature requests, improvements, and pull requests are welcome. For what to include, see the [contribution guide](CONTRIBUTING.md).

## License

Covalex Relay is distributed under the MIT license. [License text](LICENSE).
