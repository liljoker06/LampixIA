# Test fixtures

Real answers, recorded once and made small, so the tests run offline.
`tests/conftest.py` replays them (`ReplayHttp`). Any other request gets a 404,
and the real network is blocked during the tests.

| File | Recorded from | Made smaller by |
|---|---|---|
| `endoflife_products_full.json` | `https://endoflife.date/api/v1/products/full` | 9 products kept, 4 cycles each |
| `hf/<author>__<name>.json` | `https://huggingface.co/api/models/<repo>?blobs=true&expand[]=…` | kept as received, except an uploader's build path replaced by `imatrix.dat` |
| `hf/trending.json` | `https://huggingface.co/api/models?filter=gguf&sort=trendingScore` | 7 entries kept |
| `gguf/<repo>__<file>.head` | the first bytes of the GGUF file (`Range` request) | cut before the `tokenizer.ggml.*` keys (about 1 KiB each) |

`versions.yml` and `catalog.yml` are small versions of the real ones, with
lower thresholds. `catalog.yml` also lists a repository that does not exist,
to test the 404 case.

To record a new model: fetch its API answer and the first 512 KiB of its
mid-size GGUF file, cut the file before the tokenizer keys, and name both files
as above. Keep each file small: no weights, no full tokenizers.
