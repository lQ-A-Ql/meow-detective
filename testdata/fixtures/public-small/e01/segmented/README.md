# Native segmented E01 acquisition

Generated with libewf `ewfacquirestream 20260615` in EnCase 6 format.
The input contains 3,145,728 bytes, with byte `index` equal to `index % 251`.
Each native segment is limited to 1,048,576 bytes with compression disabled.
The four gzip files preserve the acquisition output without modification.

The acquisition's logical SHA-256 is
`a1feacf0d812ba4d0b0e463ed45bbd583cea1de55c54693116754b30b5794745`.
The logical MD5 is `b9e8be962fa541bad8cd7e526acd4ffc`.

```text
ewfacquirestream -q -c none -f encase6 -S 1048576 -B 3145728 -d sha256 -t segmented < segmented.raw
```

The uncompressed native segment SHA-256 values are listed below.

| Segment | SHA-256 |
| --- | --- |
| segmented.E01 | c7895d7aafdf914d4ee5b26b2d4efb06e20a836262243c813cd7cbc7e67a4f6d |
| segmented.E02 | f567cfdb8cbb6594576ad941f282c5b953595318cb45f577c4bf542f76f91c2e |
| segmented.E03 | 06d25c2eb4b06b553f3d6f205727eb712d0fe80c483f571c6d1de75fc2b61c97 |
| segmented.E04 | ec365e97bd393581a0b58148e8a23fcaab6bfd5521e487854f8154f07856d160 |

The input and images are generated test data under MIT.
