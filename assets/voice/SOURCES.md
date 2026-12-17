# Voice Search: where the sounds of names come from

Voice Search compares the sounds the recognizer heard with the sounds of every name in the library
(`crates/reborn-core/src/voice_sounds.rs`). Two sources go into reading names, both built into the program:

- `english-words.gz`: how 121,735 English words are said. From [CMUdict](https://github.com/cmusphinx/cmudict)
  commit `74790861f652b15e4ac49015a90074ad62a27690`, file `cmudict.dict`, packed by `tools/voice/make_words.py`.
  BSD style licence, `LICENSE-CMUdict.txt`.
- `crates/reborn-core/src/voice_sounds/rules.rs`: the spelling rules of Czech, Polish, Spanish, Italian, Russian
  and Ukrainian, written from the tables of [Epitran](https://github.com/dmort27/epitran) commit
  `d917be7eebbc40a113a55c927103650a8e3f2e2d` (`epitran/data/map/*.csv`) and simplified. MIT, `LICENSE-Epitran.txt`.

The Slovak, German and French rules and the English rules for words CMUdict lacks are written for Reborn.

`make_words.py` keeps the first pronunciation of every word made of letters, writes it without stress marks (a weak
"AH" as "AX") and packs the list with gzip without a time stamp, so the same CMUdict gives the same file. Rebuild:

```
curl -LO https://raw.githubusercontent.com/cmusphinx/cmudict/74790861f652b15e4ac49015a90074ad62a27690/cmudict.dict
python3 tools/voice/make_words.py cmudict.dict assets/voice/english-words.gz
```

| | Bytes | sha256 |
| --- | --- | --- |
| `cmudict.dict` | 3,618,488 | `81917843c7f44ce2b094ac63873c2c7a4cf802040792c455ba3ca406891c3d22` |
| `english-words.gz` | 791,996 | `5651e9f9cf030749a8afe1fd9b996ab8201ae492ee897567d605e5c5cb402bb6` |

Not used, because their licence (GPL-3.0) does not fit Reborn's MIT: espeak-ng, and the voice name code of Classy.
