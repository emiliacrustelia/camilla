| Case | Input (MiB) | Memory after (MiB) | Time (ms) | Result |
|---|---|---|---|---|
| text, 16 MiB | 16.00 | 81.8 | 240 | ok |
| entities, 16 MiB | 16.00 | 69.8 | 2675 | ok |
| one 16 MiB attribute value | 16.00 | 97.9 | 229 | ok |
| <b>x</b> at the node cap | 1.91 | 83.8 | 318 | ok |
| <b c></b> at the node cap | 2.15 | 44.0 | 306 | ok |
| annotated spans at the node cap | 4.67 | 98.8 | 403 | ok |
| <div> nested 128, 16 MiB text | 16.00 | 81.9 | 238 | ok |
| excerpt: <b>x</b> at the node cap | 1.91 | 83.8 | 315 | ok |
| <p> to 16 MiB | 16.00 | 17.4 | 24 | E-BUDGET |
| one tag, 2M distinct attributes | 16.11 | 17.4 | 1 | E-BUDGET |
| tags with 8 attributes, 16 MiB | 16.00 | 17.4 | 4 | E-BUDGET |
| formatting reconstruction | 8.00 | 89.9 | 347 | E-BUDGET |
| quotes in text, 16 MiB (6x when escaped) | 16.00 | 81.8 | 257 | ok |
| no-break spaces, 16 MiB (3x) | 16.00 | 49.7 | 63 | E-BUDGET |
| quotes in one attribute, 16 MiB (6x) | 16.00 | 65.8 | 69 | E-BUDGET |
| svg: quotes in text, 16 MiB (6x) | 16.00 | 97.8 | 335 | ok |
| svg: <g/> at the node cap | 1.91 | 114.4 | 206 | ok |
| svg: <g/> to 16 MiB | 16.00 | 17.4 | 24 | E-BUDGET |
| svg: 16 MiB of text | 16.00 | 97.8 | 376 | ok |
