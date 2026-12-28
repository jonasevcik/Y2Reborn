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

## The speech model (downloaded, not built in)

The player downloads the speech model when Voice Search is turned on for the first time
(`crates/reborn-platform/src/voice/download.rs`). It is ZIPA small (CR-CTC, int8) by Zhu et al.,
<https://github.com/lingjzhu/zipa>, CC BY 4.0. Its two files are unchanged from sherpa-onnx's package
`sherpa-onnx-zipa-small-crctc-multi-lang-int8-2026-02-12.tar.bz2` (release `asr-models`), which has no licence file
and was replaced once under the same name. So the download is a separate archive, packed by `tools/voice/make_model.py`
with `LICENSE-ZIPA.txt` beside the files as `LICENSE`. The packer fixes names, times and owners, so the same files
give the same archive:

```
curl -LO https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-zipa-small-crctc-multi-lang-int8-2026-02-12.tar.bz2
tar -xjf sherpa-onnx-zipa-small-crctc-multi-lang-int8-2026-02-12.tar.bz2
python3 tools/voice/make_model.py sherpa-onnx-zipa-small-crctc-multi-lang-int8-2026-02-12 zipa-small-int8.tar.bz2
```

| | Bytes | sha256 |
| --- | --- | --- |
| sherpa-onnx's package | 57,346,412 | `2f8bae9c638dc828231ccc49a806bc7684c5b3d0c1e40893266789ecd88b8e0a` |
| `model.int8.onnx` | 70,677,867 | `d22fa851fccab37d19dd04f3adf40bbccd984cba66efffbe1d29c431ce24e61a` |
| `tokens.txt` | 769 | `f8e042a0c9130532b22d03ec7cae2f75a23fbec70c450c31a8efb51787b2b8fe` |
| `LICENSE` (`LICENSE-ZIPA.txt`) | 19,551 | `b1124de22b2947694b46b5a8ca186e9f6fb59644413fc6d417a1998c73117e98` |
| `zipa-small-int8.tar.bz2` | 57,029,609 | `0f4c4f86ad2bf2d371ccfa9cf83c24320a2159b8b400d36e45ecf5db7e52a1e9` |

The image does not carry the model, so `LICENSE-ZIPA.txt` is not among the image's licence files.
