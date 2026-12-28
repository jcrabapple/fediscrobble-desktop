import { mkdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { Resvg } from '@resvg/resvg-js';

const iconsDir = resolve(import.meta.dirname, '..', 'src-tauri', 'icons');
mkdirSync(iconsDir, { recursive: true });

const ICON_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">
  <defs>
    <linearGradient id="labelGrad" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="#2ee5b5" />
      <stop offset="100%" stop-color="#ff8a5b" />
    </linearGradient>
  </defs>
  <circle cx="32" cy="32" r="30" fill="#0d1118" stroke="#263142" stroke-width="2" />
  <circle cx="32" cy="32" r="24" fill="none" stroke="#1c2534" stroke-width="1.25" />
  <circle cx="32" cy="32" r="19" fill="none" stroke="#1c2534" stroke-width="1.25" />
  <path d="M 15 25 A 20 20 0 0 1 25 15" fill="none" stroke="#2ee5b5" stroke-opacity="0.35" stroke-width="1.8" stroke-linecap="round" />
  <path d="M 49 39 A 20 20 0 0 1 39 49" fill="none" stroke="#ff8a5b" stroke-opacity="0.35" stroke-width="1.8" stroke-linecap="round" />
  <circle cx="32" cy="32" r="11.5" fill="url(#labelGrad)" />
  <circle cx="32" cy="32" r="3.2" fill="#0b0e13" />
</svg>`;

function renderPng(size) {
  const resvg = new Resvg(ICON_SVG, { fitTo: { mode: 'width', value: size } });
  return Buffer.from(resvg.render().asPng());
}

function buildIcoFromPngs(entries) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2); // ICO
  header.writeUInt16LE(entries.length, 4);

  let offset = 6 + entries.length * 16;
  const dirBuffers = [];
  const dataBuffers = [];

  for (const { size, data } of entries) {
    const dir = Buffer.alloc(16);
    dir.writeUInt8(size >= 256 ? 0 : size, 0);
    dir.writeUInt8(size >= 256 ? 0 : size, 1);
    dir.writeUInt8(0, 2);
    dir.writeUInt8(0, 3);
    dir.writeUInt16LE(1, 4);
    dir.writeUInt16LE(32, 6);
    dir.writeUInt32LE(data.length, 8);
    dir.writeUInt32LE(offset, 12);
    dirBuffers.push(dir);
    dataBuffers.push(data);
    offset += data.length;
  }

  return Buffer.concat([header, ...dirBuffers, ...dataBuffers]);
}

const png32 = renderPng(32);
const png128 = renderPng(128);
const png256 = renderPng(256);
const png512 = renderPng(512);

writeFileSync(resolve(iconsDir, '32x32.png'), png32);
writeFileSync(resolve(iconsDir, '128x128.png'), png128);
writeFileSync(resolve(iconsDir, '128x128@2x.png'), png256);
writeFileSync(resolve(iconsDir, 'icon.png'), png512);
writeFileSync(
  resolve(iconsDir, 'icon.ico'),
  buildIcoFromPngs([
    { size: 32, data: png32 },
    { size: 128, data: png128 },
    { size: 256, data: png256 },
  ]),
);

console.log('Generated Tauri icons in src-tauri/icons/');
