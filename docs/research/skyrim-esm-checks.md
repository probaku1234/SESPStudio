# Do the record layouts fit the real Skyrim.esm?

- Date: 2026-12-26 and 2026-12-27
- GitHub issue: none
- Confirmed: automated tests only, on a copy of the user's `Skyrim.esm`

## Answer

Yes, for every layout that can be edited. No record of these types had an unexpected size or order.

## Evidence

Temporary programs read every record of a type and counted what did not fit.

| What | Checked | Result |
| --- | --- | --- |
| Weapons | 2,484 | All read; links lead to the expected types |
| Recipes | 601 | 599 read as ingredient lists; the other 2 have no ingredient count |
| Outfits | 481 | 1 to 6 items each, no duplicates, only armor and leveled lists |
| Head parts | 766 | All read, with extra parts |
| NPCs | 5,118 | All read, with 12,073 head parts; faction, spell and inventory lists match their bytes |
| Fields that can be added to an NPC | 9,140 | All stand where the rule would put them |
| Armors and armor addons | 2,762 and 766 | All addon and race lists read; no field that can be added would land out of order |
| Armors and addons with `BODT` instead of `BOD2` | 10 and 766 | Every addon uses the older form |
| Texture sets | 572 | All use the expected order; the 52 decal blocks have the expected size |
| Conditions | 83,759 | None too short, none with an unknown function; 244 functions used |
| In-game names | 27,898 | All found, with `Update.esm` and `Dawnguard.esm` |
| Quest, scene, package and race groups | All | Loose fields only in one package with a doubled `PFO2` and two with a doubled `PFOR` |

The game's archives have no Korean string files. Korean names need the loose files of a translation.

## Assumed or still open

Fitting sizes do not prove that a name or meaning is right. The view-only types were not compared with
SSEEdit, and other plugins can hold forms that `Skyrim.esm` does not.

## Used in

`crates/sesp-definitions/src/skyrim.rs` and `ported.rs`.
