# How fast is it?

- Date: 2026-12-22 to 2026-12-28
- GitHub issue: none
- Confirmed: automated tests only. No value was measured on Windows or through MO2.

## Answer

On the Linux test machine, work on `Skyrim.esm` takes from about 10 ms to a few seconds. The budgets in
[TESTING.md](../TESTING.md) have not been checked against the real app.

## Evidence

Release builds, single runs. Files were often in the system's cache already.

On a copy of `Skyrim.esm`:

| Work | Time or memory |
| --- | --- |
| Names of all records from string files | 2.0 s; the app reads one group at a time |
| Names of links in a record | About 0.5 s at first, then 10 ms; 54 MB at most |
| Arranging cells and worlds | 0.15 s and 85 MB more than reading the plugin |
| Base names of placed records | About 150 MB, read once |
| Referenced by | 0.6 to 0.7 s |

On made-up plugins:

| Work | Time |
| --- | --- |
| First search for AI apps, 850,000 records, 107 MB | 0.48 s, then 7 ms |
| Records for a link, from a 230 MB master | 2.8 ms to read 3,000; 0.16 ms for each search; 576 ms for the final check |
| Labels for 700,000 placed records | 0.63 s |
| Names of 300,000 records | 0.19 s |
| Preparing a saved copy with 100,003 records | 6 to 9 ms, and 5 to 6 ms to write it |
| Checking masters of 5,000 armors | 3.5 ms, and 31 ms to prepare the result |
| 25 path suggestions in a folder of 501 files | 12 ms |

## Assumed or still open

Windows, MO2's virtual folder, slow disks, start time, scrolling and very large folders were not measured.
Developer mode shows times and memory on a real setup.

## Used in

The budgets in [TESTING.md](../TESTING.md).
