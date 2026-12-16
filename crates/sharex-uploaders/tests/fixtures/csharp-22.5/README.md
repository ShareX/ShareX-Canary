# ShareX 22.5 settings files

The three settings files as ShareX 22.5 (`legacy/`) writes them, read by `tests/it/csharp_22_5_roundtrip.rs` to
prove a 22.5 user's settings reach the Rust app whole.

| Folder | What it holds |
|---|---|
| `main` | Every serialised member of `ApplicationConfig`, `HotkeysConfig` and `UploadersConfig` set, recursively, to a value that is not its default: text `x_<path>`, numbers, flipped booleans, each enum's last value, two-flag combinations, colours with alpha, two-item lists and dictionaries, one of each image effect type, three hotkeys with their own task settings. |
| `nullstr`, `nullcoll`, `nullobj` | The same, with every text member, every list, or every nested object `null`, as Json.NET writes a member with no value. |
| `dpapifail` | `UploadersConfig.json` as 22.5's own `SettingsBase` saves it after it could not decrypt the `[JsonEncrypt]` members (a profile from another computer or Windows user): each of them `null`. |

The values are made up; none is a real account, password or token. They were written by 22.5's own C# code: the
classes filled by reflection and saved with `SettingsBase`'s own (private) `SaveToStream`, so the JSON is exactly what
22.5 writes. `UploadersConfig.json` in `main` is written without encryption, so it reads the same on every computer
(22.5 itself encrypts the `[JsonEncrypt]` members with DPAPI on Windows, and a file encrypted that way decrypts only
for the user who made it).

The program that wrote them is no longer in the repository, so they can't be made again.
