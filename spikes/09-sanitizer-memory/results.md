| Case | Input (MiB) | Memory after (MiB) | Time (ms) | Result |
|---|---|---|---|---|
| text, 16 MiB | 16.00 | 65.8 | 108 | ok |
| entities, 16 MiB | 16.00 | 53.8 | 1306 | ok |
| one 16 MiB attribute value | 16.00 | 81.8 | 484 | ok |
| <b>x</b> at the node cap | 1.91 | 83.8 | 191 | ok |
| <b c></b> at the node cap | 2.15 | 44.0 | 371 | ok |
| annotated spans at the node cap | 4.67 | 86.6 | 310 | ok |
| <div> nested 128, 16 MiB text | 16.00 | 81.9 | 204 | ok |
| excerpt: <b>x</b> at the node cap | 1.91 | 83.8 | 195 | ok |
| <p> to 16 MiB | 16.00 | 17.4 | 28 | E-BUDGET |
| one tag, 2M distinct attributes | 16.11 | 17.4 | 1 | E-BUDGET |
| tags with 8 attributes, 16 MiB | 16.00 | 17.4 | 48 | E-BUDGET |
| formatting reconstruction | 8.00 | 89.9 | 461 | E-BUDGET |
| quotes in text, 16 MiB (6x when escaped) | 16.00 | 65.8 | 115 | ok |
| no-break spaces, 16 MiB (3x) | 16.00 | 49.7 | 48 | E-BUDGET |
| quotes in one attribute, 16 MiB (6x) | 16.00 | 65.8 | 446 | E-BUDGET |
| svg: quotes in text, 16 MiB (6x) | 16.00 | 81.8 | 156 | ok |
| assert_policy: entities, 16 MiB | 16.00 | 49.7 | 2548 | ok |
| assert_policy: <b>x</b> at the node cap | 1.91 | 83.8 | 382 | ok |
| <style> quote hides one tag of 237,500 attributes | 1.71 | 3.1 | 0 | E-BUDGET |
| formatting elements: 126 nested <b> of 1,000 attributes, then 360 more | 3.19 | 28.2 | 3132 | ok |
| formatting elements, as above, with 27-byte names sharing 24 | 13.88 | 39.0 | 4078 | ok |
| svg: one tag of 999 attributes, 16,003-byte names sharing 16,000 | 15.25 | 16.6 | 1 | E-BUDGET |
| svg: 256 namespaces (128 on the root, 127 declaring elements) | 0.00 | 1.5 | 0 | ok |
| svg: namespace flood (998 on the root, 70,000 declaring elements) | 1.09 | 2.4 | 27 | E-BUDGET |
| svg: <?a?> x 2,000,000 | 9.54 | 31.9 | 43 | E-BUDGET |
| svg: a comment quote hides one tag of 65,534 attributes | 0.61 | 1.9 | 0 | E-BUDGET |
| svg: <g/> at the node cap | 1.91 | 114.4 | 305 | ok |
| svg: <g/> to 16 MiB | 16.00 | 17.4 | 39 | E-BUDGET |
| svg: 16 MiB of text | 16.00 | 81.8 | 177 | ok |
