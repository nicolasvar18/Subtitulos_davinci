# Traditional to simplified characters

`simplified.txt` comes from `data/dictionary/TSCharacters.txt` of
[OpenCC](https://github.com/BYVoid/OpenCC), commit `5c764a5a886f46eb365656ed91a0410d7162fac6`
(SHA-256 `9ff46a7d30e5765375eb13d33f2b03a34d298913caf2b120380679f33ae1642d`),
Copyright Carbo Kuo and contributors, Apache License 2.0 (see `LICENSE`).

Changes: one pair for each line, with the first of the simplified characters OpenCC gives,
and without the characters that stay the same. `乾` is left out, since it is also right in
simplified words such as 乾隆 and 乾坤.

`../chinese.rs` reads it. Only the data is used, not the OpenCC code.
