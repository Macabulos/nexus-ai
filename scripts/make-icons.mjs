// Generate every NEXUS icon and installer image from the brand SVG.
//
//   node scripts/make-icons.mjs
//
// Outputs:
//   desktop/icons/{32x32.png,128x128.png,128x128@2x.png,icon.png,icon.ico}
//   desktop/installer/{header.bmp,sidebar.bmp}
//   scripts/.preview/*.png  (preview copies for review)

import sharp from 'sharp';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const iconsDir = path.join(root, 'desktop', 'icons');
const installerDir = path.join(root, 'desktop', 'installer');
const previewDir = path.join(root, 'scripts', '.preview');
for (const dir of [iconsDir, installerDir, previewDir]) fs.mkdirSync(dir, { recursive: true });

const iconSvg = fs.readFileSync(path.join(root, 'branding', 'icon.svg'), 'utf8');

async function renderSvg(svg, width, height) {
  return sharp(Buffer.from(svg), { density: 300 })
    .resize(width, height, { fit: 'fill' })
    .png()
    .toBuffer();
}

async function renderPng(size) {
  return sharp(Buffer.from(iconSvg), { density: 600 }).resize(size, size, { fit: 'fill' }).png().toBuffer();
}

async function rgbaOf(pngBuffer, size) {
  return sharp(pngBuffer).ensureAlpha().raw().toBuffer({ resolveWithObject: true });
}

// ---- ICO writer (BMP DIB entries, PNG for 256) ------------------------------

function bmpEntry(rgba, size) {
  const header = Buffer.alloc(40);
  header.writeUInt32LE(40, 0);
  header.writeInt32LE(size, 4);
  header.writeInt32LE(size * 2, 8);
  header.writeUInt16LE(1, 12);
  header.writeUInt16LE(32, 14);
  header.writeUInt32LE(0, 16);
  const andRow = Math.ceil(size / 32) * 4;
  const xorSize = size * size * 4;
  const andSize = andRow * size;
  header.writeUInt32LE(xorSize + andSize, 20);

  const xor = Buffer.alloc(xorSize);
  for (let y = 0; y < size; y++) {
    const srcY = size - 1 - y;
    for (let x = 0; x < size; x++) {
      const s = (srcY * size + x) * 4;
      const d = (y * size + x) * 4;
      xor[d] = rgba[s + 2];
      xor[d + 1] = rgba[s + 1];
      xor[d + 2] = rgba[s];
      xor[d + 3] = rgba[s + 3];
    }
  }
  const and = Buffer.alloc(andSize, 0);
  for (let y = 0; y < size; y++) {
    const srcY = size - 1 - y;
    for (let x = 0; x < size; x++) {
      const a = rgba[(srcY * size + x) * 4 + 3];
      if (a === 0) and[y * andRow + (x >> 3)] |= 0x80 >> (x & 7);
    }
  }
  return Buffer.concat([header, xor, and]);
}

function buildIco(entries) {
  const count = entries.length;
  const dir = Buffer.alloc(6 + 16 * count);
  dir.writeUInt16LE(0, 0);
  dir.writeUInt16LE(1, 2);
  dir.writeUInt16LE(count, 4);
  let offset = 6 + 16 * count;
  entries.forEach((entry, i) => {
    const o = 6 + i * 16;
    dir.writeUInt8(entry.size >= 256 ? 0 : entry.size, o);
    dir.writeUInt8(entry.size >= 256 ? 0 : entry.size, o + 1);
    dir.writeUInt8(0, o + 2);
    dir.writeUInt8(0, o + 3);
    dir.writeUInt16LE(1, o + 4);
    dir.writeUInt16LE(32, o + 6);
    dir.writeUInt32LE(entry.data.length, o + 8);
    dir.writeUInt32LE(offset, o + 12);
    offset += entry.data.length;
  });
  return Buffer.concat([dir, ...entries.map((e) => e.data)]);
}

// ---- BMP writer (24-bit, bottom-up) ----------------------------------------

function toBmp24(rgba, width, height) {
  const rowSize = Math.ceil((width * 3) / 4) * 4;
  const pixelSize = rowSize * height;
  const file = Buffer.alloc(54 + pixelSize);
  file.write('BM', 0, 'ascii');
  file.writeUInt32LE(54 + pixelSize, 2);
  file.writeUInt32LE(54, 10);
  file.writeUInt32LE(40, 14);
  file.writeInt32LE(width, 18);
  file.writeInt32LE(height, 22);
  file.writeUInt16LE(1, 26);
  file.writeUInt16LE(24, 28);
  file.writeUInt32LE(pixelSize, 34);
  file.writeInt32LE(2835, 38);
  file.writeInt32LE(2835, 42);
  for (let y = 0; y < height; y++) {
    const srcY = height - 1 - y;
    for (let x = 0; x < width; x++) {
      const s = (srcY * width + x) * 4;
      const d = 54 + y * rowSize + x * 3;
      file[d] = rgba[s + 2];
      file[d + 1] = rgba[s + 1];
      file[d + 2] = rgba[s];
    }
  }
  return file;
}

async function renderInstallerBmp(svg, width, height, outFile, previewName) {
  const png = await renderSvg(svg, width, height);
  const { data, info } = await sharp(png).removeAlpha().raw().toBuffer({ resolveWithObject: true });
  if (info.width !== width || info.height !== height) {
    throw new Error(`unexpected size ${info.width}x${info.height} for ${outFile}`);
  }
  fs.writeFileSync(outFile, toBmp24(data, width, height));
  fs.writeFileSync(path.join(previewDir, previewName), png);
}

// ---- Installer artwork ------------------------------------------------------

const FONT = "'Segoe UI', 'Segoe UI Variable Display', 'Helvetica Neue', Arial, sans-serif";

const headerSvg = `
<svg xmlns="http://www.w3.org/2000/svg" width="300" height="114" viewBox="0 0 300 114">
  <defs>
    <linearGradient id="hbg" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0" stop-color="#060a12"/>
      <stop offset="0.7" stop-color="#0a1526"/>
      <stop offset="1" stop-color="#0e2138"/>
    </linearGradient>
    <linearGradient id="hring" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#6ef7da"/><stop offset="0.5" stop-color="#38bdf8"/><stop offset="1" stop-color="#7c86ff"/>
    </linearGradient>
  </defs>
  <rect width="300" height="114" fill="url(#hbg)"/>
  <g stroke="#1b3350" stroke-width="1" opacity="0.55">
    <path d="M0 96 H300"/><path d="M0 104 H300"/>
    <path d="M232 0 V114" opacity="0.4"/>
  </g>
  <circle cx="253" cy="30" r="34" fill="#38bdf8" opacity="0.14"/>
  <g transform="translate(20 18) scale(0.148)">
    <path d="M256 80 L408 167.5 V342.5 L256 430 L104 342.5 V167.5 Z" fill="#0a1322" stroke="url(#hring)" stroke-width="26" stroke-linejoin="round"/>
    <path d="M188 334 V180 L324 334 V180" fill="none" stroke="#eaf6ff" stroke-width="42" stroke-linecap="round" stroke-linejoin="round"/>
    <circle cx="256" cy="80" r="18" fill="#6ef7da"/>
  </g>
  <text x="102" y="57" font-family="${FONT}" font-size="30" font-weight="700" letter-spacing="5" fill="#f2fbff">NEXUS</text>
  <text x="103" y="77" font-family="${FONT}" font-size="10.5" font-weight="600" letter-spacing="1.6" fill="#5eead4">AI COMPUTER ASSISTANT</text>
  <text x="103" y="96" font-family="${FONT}" font-size="8.5" letter-spacing="0.6" fill="#8aa3bd">Plan · Act · Verify · On your PC</text>
</svg>`;

const sidebarSvg = `
<svg xmlns="http://www.w3.org/2000/svg" width="328" height="628" viewBox="0 0 328 628">
  <defs>
    <linearGradient id="sbg" x1="0" y1="0" x2="0.4" y2="1">
      <stop offset="0" stop-color="#0d1b2e"/>
      <stop offset="0.5" stop-color="#070d17"/>
      <stop offset="1" stop-color="#04070c"/>
    </linearGradient>
    <linearGradient id="sring" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#6ef7da"/><stop offset="0.5" stop-color="#38bdf8"/><stop offset="1" stop-color="#7c86ff"/>
    </linearGradient>
    <radialGradient id="sglow" cx="50%" cy="26%" r="46%">
      <stop offset="0" stop-color="#38bdf8" stop-opacity="0.32"/>
      <stop offset="1" stop-color="#38bdf8" stop-opacity="0"/>
    </radialGradient>
  </defs>
  <rect width="328" height="628" fill="url(#sbg)"/>
  <rect width="328" height="628" fill="url(#sglow)"/>
  <g stroke="#16304d" stroke-width="1" opacity="0.5">
    <path d="M0 120 H328"/><path d="M0 150 H328"/><path d="M0 470 H328"/><path d="M0 500 H328"/><path d="M0 530 H328"/>
    <path d="M40 0 V628"/><path d="M288 0 V628"/>
  </g>
  <g transform="translate(72 92) scale(0.36)">
    <path d="M256 80 L408 167.5 V342.5 L256 430 L104 342.5 V167.5 Z" fill="#0a1322" stroke="url(#sring)" stroke-width="22" stroke-linejoin="round"/>
    <path d="M188 334 V180 L324 334 V180" fill="none" stroke="#eaf6ff" stroke-width="38" stroke-linecap="round" stroke-linejoin="round"/>
    <circle cx="256" cy="80" r="17" fill="#6ef7da"/>
    <circle cx="104" cy="167.5" r="10" fill="#38bdf8"/>
    <circle cx="408" cy="342.5" r="10" fill="#7c86ff"/>
  </g>
  <text x="164" y="316" text-anchor="middle" font-family="${FONT}" font-size="46" font-weight="700" letter-spacing="9" fill="#f2fbff">NEXUS</text>
  <text x="163" y="344" text-anchor="middle" font-family="${FONT}" font-size="14.5" font-weight="600" letter-spacing="3.2" fill="#5eead4">AI</text>
  <text x="164" y="386" text-anchor="middle" font-family="${FONT}" font-size="16" fill="#a9c2dc">Your Personal AI</text>
  <text x="164" y="408" text-anchor="middle" font-family="${FONT}" font-size="16" fill="#a9c2dc">Computer Assistant</text>
  <text x="164" y="548" text-anchor="middle" font-family="${FONT}" font-size="13" font-weight="600" letter-spacing="1.4" fill="#5eead4">PLAN  ·  ACT  ·  VERIFY</text>
  <text x="164" y="574" text-anchor="middle" font-family="${FONT}" font-size="12.5" fill="#7d95b0">Local memory. Explicit consent.</text>
  <text x="164" y="594" text-anchor="middle" font-family="${FONT}" font-size="12.5" fill="#7d95b0">Private by design.</text>
</svg>`;

// ---- Build everything -------------------------------------------------------

async function main() {
  // PNG icons
  const sizes = [
    ['32x32.png', 32],
    ['128x128.png', 128],
    ['128x128@2x.png', 256],
    ['icon.png', 512],
  ];
  for (const [name, size] of sizes) {
    const png = await renderPng(size);
    fs.writeFileSync(path.join(iconsDir, name), png);
    if (size === 512) fs.writeFileSync(path.join(previewDir, 'icon-512.png'), png);
  }

  // ICO with 16..256
  const icoSizes = [16, 24, 32, 48, 64, 128, 256];
  const entries = [];
  for (const size of icoSizes) {
    const png = await renderPng(size);
    if (size >= 256) {
      entries.push({ size, data: png });
    } else {
      const { data } = await rgbaOf(png, size);
      entries.push({ size, data: bmpEntry(data, size) });
    }
    if (size === 256) fs.writeFileSync(path.join(previewDir, 'icon-256.png'), png);
  }
  fs.writeFileSync(path.join(iconsDir, 'icon.ico'), buildIco(entries));

  // Installer bitmaps
  await renderInstallerBmp(headerSvg, 150, 57, path.join(installerDir, 'header.bmp'), 'header.png');
  await renderInstallerBmp(sidebarSvg, 164, 314, path.join(installerDir, 'sidebar.bmp'), 'sidebar.png');

  console.log('NEXUS icons:');
  for (const f of fs.readdirSync(iconsDir)) {
    console.log(`  desktop/icons/${f}  ${fs.statSync(path.join(iconsDir, f)).size} bytes`);
  }
  for (const f of fs.readdirSync(installerDir)) {
    console.log(`  desktop/installer/${f}  ${fs.statSync(path.join(installerDir, f)).size} bytes`);
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
