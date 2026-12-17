# Geetanagar 3D

An open-world 3D walk-around game set in the Geetanagar, Narikalbari, Ambikagiri Nagar, Hatigarh, and Zoo Road corridor of Guwahati, Assam.

Explore real neighbourhood streets from dawn to dusk, grab *lal sah* at roadside stalls, talk with locals and shopkeepers, kick a football on Geetanagar Field, ride scooters through Guwahati traffic, and take in the hills, flyovers, and temple courtyards at your own pace.

---

## How to Play (Windows 11)

1. Download **`geetanagar-3d-v0.3.0-windows-x64.zip`** from the [Releases](https://github.com/dhrrishitvdeka/geetanagar-3d-playable/releases) page.
2. Extract the entire zip folder anywhere on your PC (keep `geetanagar-3d.exe`, `data/`, `assets/`, and `run.bat` together in the same folder).
3. Double-click **`run.bat`** or **`geetanagar-3d.exe`** to start playing.

---

## Controls

| Key / Input | What it does |
| :--- | :--- |
| `W` `A` `S` `D` or Arrow Keys | Walk / drive |
| Mouse | Look around |
| `Shift` | Sprint (or move faster in Fly mode) |
| `Space` | Jump (or rise in Fly mode) |
| `C` or `Ctrl` | Crouch (or lower in Fly mode) |
| `E` or `F` | Talk to people, interact, pick up items, or get on/off a scooter |
| `V` | Switch between third-person and first-person view |
| `M` | Open the neighbourhood map |
| `J` | Open your quest journal |
| `I` | Open your inventory |
| `H` | Show controls and help |
| `P` | Take a photo |
| `F2` | Toggle Fly mode to explore from above |
| `Esc` | Pause menu, graphics quality, and settings |

---

## What You'll Find in Geetanagar

- **Real Guwahati Streets & Landmarks:** Stroll across a 2 km corridor linking Geetanagar Field, Geeta Mandir, Narikalbari hill lanes, Zoo Road, Mother Teresa Road Flyover, Bharalu River, Shraddhanjali Kanan, and the edge of Assam State Zoo.
- **Neighbourhood Architecture:** Classic Assam-type *ekra* houses with tin roofs and verandas, multi-storey apartments with balconies and rooftop water tanks, busy bazaar shops with rolling shutters and colourful signboards, residential compound gates, and roadside tea (*sah*) and *tamul-pan* stalls.
- **People & Daily Life:** Animated residents, shopkeepers, commuters, schoolchildren, elders, and street-corner *adda* groups dressed in everyday Guwahati outfits—including *mekhela chador*, kurtas with *gamosa* scarves, school uniforms, and traffic police vests.
- **Living City & Wildlife:** Buses, cars, autos, and scooters cruising the roads; pigeons, mynas, house crows, and soaring black kites overhead; street dogs (including Pori), cows, hillside goats, and macaques near the zoo and hill trees.
- **Quests & Soundscape:** 11 local quests and stories to follow, paired with a dynamic day-to-night sky and street sounds—morning bells, bird calls, bazaar chatter, traffic horns, and evening ambience.

---

## Building from Source (Optional)

If you prefer to compile the game yourself on Windows 11, you will need [Rust](https://www.rust-lang.org/tools/install) (stable `1.80+`) and the Visual Studio C++ Build Tools:

```powershell
cargo run --release -p geet-app
```

---

## Credits & License

- Game source code is released under the [MIT License](LICENSE).
- Third-party textures, 3D models, character rigs, animations, and map data attributions (Poly Haven, Quaternius, OpenStreetMap, and Copernicus DEM) are listed in [CREDITS.md](CREDITS.md) and [WORLD_ACCURACY.md](WORLD_ACCURACY.md).
