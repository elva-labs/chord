# Known answers

Vectors from outside Chord that its account crypto must reproduce, each with the fields its source gives. None is changed by hand.

- `api-hybrid.json`: hybrid certificates and a rotation statement that the account API made from fixed seeds and fixed ML-DSA `rnd` values. Chord signs the same inputs and must give the same bytes. Source: `api/tests/vectors/hybrid.json` in elva-labs/chord-account at tag `wire-v0.2.0`.
- `acvp-ml-dsa-65.json`: ML-DSA-65 key generation (`tcId` 26 to 29) and verification (`tcId` 32, 33, 37, 38, 40, 43 and 44, external interface, pure), as the account API selected them. Source: `api/tests/vectors/acvp/ml-dsa-65.json` in elva-labs/chord-account at tag `wire-v0.2.0`, a selection from the `internalProjection.json` files of `ML-DSA-keyGen-FIPS204` and `ML-DSA-sigVer-FIPS204` in usnistgov/ACVP-Server at commit `c719d09ba78c58c8a2083f0967c23fafb2e088bc`.
- `acvp-ml-dsa-65-siggen.json`: ML-DSA-65 signing, external interface, pure, from `gen-val/json-files/ML-DSA-sigGen-FIPS204/internalProjection.json` in usnistgov/ACVP-Server at commit `c719d09ba78c58c8a2083f0967c23fafb2e088bc`. Two groups: `tgId` 3, deterministic, with `tcId` 32, 34, 43 and 45, and `tgId` 15, hedged, with `tcId` 213, 223, 224 and 225: the shortest messages of each group and its case with an empty context (45 and 223). Each case's `sk` is the expanded 4,032-byte key, not a seed.
- `xwing.json`: all three vectors of Appendix C of draft-connolly-cfrg-xwing-kem-11 (https://www.ietf.org/archive/id/draft-connolly-cfrg-xwing-kem-11.txt), with the draft's field names.
- `hpke-xwing.json`: the entry for KEM `0x647a` (X-Wing), KDF `0x0001` (HKDF-SHA256), AEAD `0x0003` (ChaCha20-Poly1305), base mode, from `test-vectors.json` of draft-ietf-hpke-pq in hpkewg/hpke-pq at commit `6433c8fce0b8b749dfc86c1095081a88698ccfab`. The source carries no numbered revision.

All were fetched on 2026-12-03.
