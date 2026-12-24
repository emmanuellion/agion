# Third-party notices

Agion is distributed under the MIT License (see [LICENSE](LICENSE)).

It bundles or launches third-party components with their own licenses:

- **llama.cpp / ggml** — MIT License. See the
  [llama.cpp repository](https://github.com/ggml-org/llama.cpp) and the
  [Olala fork](https://github.com/OVHai-LLM/llama.cpp).
- **Olala model weights** — not part of this repository. They remain subject
  to their own license and redistribution terms.
- **Python runtime and Python packages** — the embedded Python runtime and the
  Office libraries (`python-docx`, `openpyxl`, `python-pptx`, `Pillow`,
  `PyMuPDF`, `mammoth`) retain their respective licenses.
- **Geist and Geist Mono** fonts: SIL Open Font License 1.1. See the
  [Geist repository](https://github.com/vercel/geist-font).
- **highlight.js** (syntax colours): BSD 3-Clause License.
- **xterm.js** and its fit addon (terminal): MIT License.
- **portable-pty** (terminal): MIT License.
- **qrcodegen** (QR code of the phone page): MIT License.
- **Tauri, React and other dependencies** — see `package-lock.json`,
  `src-tauri/Cargo.lock` and the upstream projects.

This notice does not replace the license files of those components.
