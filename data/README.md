# Bundled word lists

The application bundles three lists. Their licensing terms are independent of the MIT license for the application code. Keep the corresponding notice with source and binary redistributions.

| File | Source and use | Notice |
| --- | --- | --- |
| `words.txt` | Myanmar spelling book word list | [`LICENSE-wordlist`](LICENSE-wordlist); the source and permission information should be documented when confirmed |
| `wiktionary.txt` | Myanmar Wiktionary page titles from the 2015-09-01 dump, extracted by the Kanaung wordlists project; entries are tagged Wiktionary in the app | [`LICENSE-wiktionary.txt`](LICENSE-wiktionary.txt), which identifies CC BY-SA |
| `burmese-word-list.txt` | Myanmar Karen Word Lists by LeRoy Benjamin Sharon; entries not found in the other sources are tagged word list | [`LICENSE-burmese-word-list.txt`](LICENSE-burmese-word-list.txt), including its redistribution conditions |

The build script normalizes and filters supplementary list content before embedding it. The source files remain in this repository so builds can be reproduced.
