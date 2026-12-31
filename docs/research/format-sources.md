# Where do the format rules come from?

- Date: 2026-12-22 to 2026-12-26
- GitHub issue: none
- Confirmed: not checked, unless a line says so

## Answer

SSEEdit's source is the reference, on branch `dev-4.1.6`. Other sources fill in what it does not say.

## Evidence

Record layouts, in [`Core/wbDefinitionsTES5.pas`](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas)
and [`Core/wbDefinitionsCommon.pas`](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsCommon.pas):

- [Armor addon](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas#L4015-L4048)
- [Texture set](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas#L5046-L5058)
- [Recipe](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas#L8007-L8015)
- [Weapon](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas#L10201-L10210)

The branch moves, so line numbers can shift. The commit that was converted is in the
[README of `sesp-definitions`](../../crates/sesp-definitions/README.md).

FormIDs and masters:

- [`NewFormID` in `Core/wbImplementation.pas`](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbImplementation.pas#L11882-L11974):
  next object ID in the header, lower limit, used IDs, wrapping around, running out
- [File-relative master index](https://stepmodifications.org/wiki/Guide%3APlugins_Files)
- [Light plugin ranges](https://dyndolod.info/Messages/Invalid-Object-ID) and
  [BEES](https://www.nexusmods.com/skyrimspecialedition/mods/106441)
- [Master cleaning in SSEEdit](https://tes5edit.github.io/docs/7-mod-cleaning-and-error-checking.html)

Plugin files:

- [File header fields](https://esp-parser.readthedocs.io/en/latest/_modules/esp_parser/records/_tes4.html)
- [Localized texts](https://baddogskyrim.github.io/BethesdaLibrary/file-formats/plugins/) and
  [order of the top groups](https://baddogskyrim.github.io/BethesdaLibrary/file-formats/plugins/#top-group-order-skyrimesm)

Plugin list under MO2:

- MO2 can map the profile's `plugins.txt` to the game's folder in local app data:
  [MO2's Skyrim SE mappings](https://github.com/ModOrganizer2/modorganizer-game_skyrimSE/blob/3512bdb0f4b12b3a2215394f6b7b383dd7f6b1c8/src/gameskyrimse.cpp#L272-L282)
- SSEEdit combines that list with the official masters, Creation Club files and dependencies:
  [`Core/wbLoadOrder.pas`](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbLoadOrder.pas),
  [module selection](https://tes5edit.github.io/whatsnew)
- The user saw the profile's plugins in SESPstudio when it was started through MO2.

Licenses, as seen in the projects' metadata: xEdit is MPL-2.0;
[esplugin](https://github.com/Ortham/esplugin), [libloadorder](https://github.com/Ortham/libloadorder) and
[Mutagen](https://github.com/Mutagen-Modding/Mutagen) are GPL-3.0. Check the license again before using any source.

## Assumed or still open

- Whether the game needs the top groups in that order
- The exact ID limits of light plugins in each game version. A newer header version alone does not make the wider range safe.
- SESPstudio's plugin order is not the full Skyrim load order.

## Used in

`sesp-definitions`, `sesp-format`, and copying and master cleaning in `sesp-service`.
