# Maintainer-supplied support artwork

The WeChat Pay and Alipay images were provided by Gordon-li-PCC for inclusion in XStreamPad and its public project repository. They are voluntary donation links, not license purchase or feature-unlock mechanisms. They are not upstream XMouse donation destinations.

`qq-group.png` is the supplied community join-code image for QQ group 376397536, published at the maintainer's request for support and feedback. It is separate from the payment QR codes.

`*-original.jpg` preserves the supplied artwork. `*-qr.png` contains only the QR region with a white quiet zone. The matching 512 × 512 RGBA files are embedded in the app so no image download, runtime file, or extra decoding library is needed. Texture sampling is nearest-neighbor, and the settings page provides a larger preview.

To regenerate, install Pillow and run `python tools/prepare-support-images.py` from the project root. The release preparation checked that both cropped QR images decode to the same payloads as the supplied originals.
