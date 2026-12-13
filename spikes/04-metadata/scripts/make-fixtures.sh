#!/usr/bin/env bash
# Regenerates spikes/04-metadata/fixtures for spike S12 (01 §3.4, DEC-14 D10,
# 04 M12(b)). Needs exiftool and macOS sips (HEIC). All metadata values are
# fake: "Test Owner", SN-TEST-0001, LENS-TEST-0002, a GPS point in the open
# Atlantic (0.5 N, 25.5 W), city "Testville", country "Testland".
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

command -v exiftool >/dev/null || { echo "exiftool is required" >&2; exit 1; }
command -v sips >/dev/null || { echo "sips (macOS) is required for HEIC" >&2; exit 1; }

BASE=out/base
FIX=fixtures
rm -rf "$BASE"
mkdir -p "$BASE" "$FIX"
rm -f "$FIX"/*.jpg "$FIX"/*.png "$FIX"/*.webp "$FIX"/*.heic "$FIX"/*.exiftool.txt

# 1. Synthetic 64x48 base images (image crate), then HEIC through sips.
cargo run --locked --offline -q -- gen-base "$BASE"
sips -s format heic "$BASE/base.png" --out "$BASE/base.heic" >/dev/null

# 2. Sensitive metadata. exiftool skips what a format can't hold (IPTC in
#    WebP and HEIC, ICC in HEIC); the dumps record what each file carries.
cat > "$BASE/sensitive.args" <<EOF
-n
-EXIF:GPSVersionID=2 3 0 0
-EXIF:GPSLatitude=0.5
-EXIF:GPSLatitudeRef=N
-EXIF:GPSLongitude=25.5
-EXIF:GPSLongitudeRef=W
-EXIF:GPSAltitude=12
-EXIF:GPSAltitudeRef=0
-EXIF:Make=TestMake
-EXIF:Model=TestCam 1
-EXIF:LensModel=TestLens 50mm
-EXIF:SerialNumber=SN-TEST-0001
-EXIF:LensSerialNumber=LENS-TEST-0002
-EXIF:OwnerName=Test Owner
-EXIF:Orientation=6
-EXIF:Artist=Test Artist
-EXIF:Copyright=Test Copyright Holder
-XMP-exif:GPSLatitude=0.5
-XMP-exif:GPSLongitude=-25.5
-XMP-exif:GPSAltitude=12
-XMP-aux:SerialNumber=SN-TEST-0001
-XMP-aux:LensSerialNumber=LENS-TEST-0002
-XMP-aux:OwnerName=Test Owner
-XMP-exifEX:SerialNumber=SN-TEST-0001
-XMP-exifEX:LensSerialNumber=LENS-TEST-0002
-XMP-exifEX:OwnerName=Test Owner
-XMP-photoshop:City=Testville
-XMP-photoshop:State=Test State
-XMP-photoshop:Country=Testland
-XMP-iptcCore:Location=Test Sublocation
-XMP-iptcCore:CountryCode=ZZ
-XMP-iptcExt:LocationCreatedCity=Testville
-XMP-iptcExt:LocationCreatedCountryName=Testland
-XMP-dc:Title=Synthetic S12 fixture
-XMP-dc:Creator=Test Artist
-XMP-dc:Rights=Test Copyright Holder
-IPTC:City=Testville
-IPTC:Sub-location=Test Sublocation
-IPTC:Province-State=Test State
-IPTC:Country-PrimaryLocationName=Testland
-IPTC:Country-PrimaryLocationCode=ZZZ
-IPTC:ObjectName=Synthetic S12 fixture
-IPTC:By-line=Test Artist
-IPTC:CopyrightNotice=Test Copyright Holder
-ICC_Profile<=$BASE/test.icc
EOF

for ext in jpg png webp heic; do
  cp "$BASE/base.$ext" "$FIX/sensitive.$ext"
  cp "$BASE/base.$ext" "$FIX/clean.$ext"
done

# Little-endian EXIF in PNG and WebP, big-endian (exiftool's default) in
# JPEG and HEIC, so both byte orders are exercised.
for ext in jpg heic; do
  exiftool -q -overwrite_original -@ "$BASE/sensitive.args" "$FIX/sensitive.$ext"
done
for ext in png webp; do
  exiftool -q -overwrite_original -ExifByteOrder=II -@ "$BASE/sensitive.args" "$FIX/sensitive.$ext"
done

# 3. Clean controls: Orientation only.
for ext in jpg png webp heic; do
  exiftool -q -overwrite_original -n -EXIF:Orientation=6 "$FIX/clean.$ext"
done

# HEIF display orientation is the irot property, not the EXIF tag: set a
# 90 degree clockwise rotation (irot 3) to match Orientation 6.
for f in "$FIX/sensitive.heic" "$FIX/clean.heic"; do
  exiftool -q -overwrite_original -QuickTime:Rotation=90 "$f"
done

# 4. PNG with EXIF in a tEXt "Raw profile type exif" chunk (ImageMagick style).
cargo run --locked --offline -q -- gen-rawprofile "$FIX/sensitive.jpg" "$BASE/base.png" "$FIX/rawprofile.png"

# 5. What each fixture carries.
for f in "$FIX"/*.jpg "$FIX"/*.png "$FIX"/*.webp "$FIX"/*.heic; do
  exiftool -a -G1 -s -n --System:all --ExifTool:all "$f" > "$f.exiftool.txt"
done
ls -l "$FIX"
