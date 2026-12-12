// Compose the real native PNG pass on the Studio canvas. No desktop or network.
import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { resolve } from 'node:path'
import assert from 'node:assert/strict'

const [checkout, input] = process.argv.slice(2)
if (!input) throw Error('node examples/personal-assistant/render.mjs <artwork checkout> <native.bgra>')
const require = createRequire(resolve(checkout, 'package.json'))
const sharp = require('sharp')
const { Resvg } = require('@resvg/resvg-js')
const design = JSON.parse(readFileSync('crates/agent-buddy-daemon/studio/system.json'))
const colors = design.theme.light
const leads = ['Xiao L', 'Xiao X', 'Xiao C']
const samples = ['Idle', 'Thinking', 'Searching', 'Executing', 'MCP', 'Waiting', 'Failed', 'CUA', 'Success', 'Speaking']
const length = samples.map((_, i) => i === 0 ? 88 : 30)
const count = length.reduce((a, b) => a + b)
const pixels = readFileSync(input)
const size = 160
const bytes = size * size * 4
assert.equal(pixels.length, count * bytes * leads.length)

function layer(w, h, labels) {
  const text = labels.map(([word, x, y, font, fill, anchor = 'middle']) =>
    `<text x="${x}" y="${y}" font-weight="600" text-anchor="${anchor}" font-size="${font}" fill="${fill}">${word}</text>`).join('')
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" font-family="Segoe UI, sans-serif">
    <rect width="100%" height="100%" fill="${colors.canvas}"/>${text}</svg>`
  return Buffer.from(new Resvg(svg).render().pixels)
}

// Canvas is premultiplied BGRA. Composite directly, without double multiplying alpha.
function draw(dst, width, left, top, frame, lead) {
  let src = (frame * leads.length + lead) * bytes
  for (let y = 0; y < size; y++) {
    let offset = ((top + y) * width + left) * 4
    for (let x = 0; x < size; x++, offset += 4, src += 4) {
      const a = 1 - pixels[src + 3] / 255
      for (let c = 0; c < 3; c++) {
        dst[offset + c] = Math.min(255, Math.round(pixels[src + 2 - c] + a * dst[offset + c]))
      }
    }
  }
}

const width = 576, height = 240
const movie = Buffer.alloc(width * height * 4 * count)
const sheetWidth = 1760, sheetHeight = 560
const tone = word => ({Failed: colors.danger, Waiting: colors.warning, Success: colors.success,
  MCP: colors.action, CUA: colors.action})[word] ?? colors.text
const sheet = layer(sheetWidth, sheetHeight, [
  ...samples.map((word, i) => [word, 220 + i * 160, 54, 24, tone(word)]),
  ...leads.map((word, i) => [word, 76, 160 + i * 160, 24, colors.secondary]),
])
let index = 0
for (const [i, word] of samples.entries()) {
  const base = layer(width, height, [
    [word, 28, 34, 24, tone(word), 'start'],
    [design.products.buddy, width - 28, 32, 16, colors.secondary, 'end'],
    ...leads.map((lead, j) => [lead, 104 + j * 184, 218, 16, colors.text]),
  ])
  for (let j = 0; j < leads.length; j++) draw(sheet, sheetWidth, 140 + i * 160, 72 + j * 160, index + 8, j)
  for (let frame = 0; frame < length[i]; frame++, index++) {
    const dest = movie.subarray(index * base.length, (index + 1) * base.length)
    base.copy(dest)
    for (let j = 0; j < leads.length; j++) draw(dest, width, 24 + j * 184, 40, index, j)
  }
}
const dir = 'docs/assets/voxy/'
const slots = ['idle', 'look', 'work', 'happy', 'warn']
const petSheet = layer(960, sheetHeight, [
  ...slots.map((word, i) => [word, 220 + i * 160, 54, 24, colors.text]),
  ...leads.map((word, i) => [word, 76, 160 + i * 160, 24, colors.secondary]),
])
const tiles = []
for (const [row, id] of ['classic', 'fold', 'chick'].entries()) {
  for (const [col, slot] of slots.entries()) {
    const path = 'crates/agent-buddy-daemon/studio/pets/' + id + '/' + slot + '.png'
    const image = await sharp(path).resize(128, 128).png().toBuffer()
    tiles.push({input: image, left: 156 + col * size, top: 88 + row * size})
  }
}
await sharp(petSheet, {raw: {width: 960, height: sheetHeight, channels: 4}})
  .composite(tiles).webp({quality: 94}).toFile(dir + 'pet-poses.webp')
await sharp(sheet, {raw: {width: sheetWidth, height: sheetHeight, channels: 4}})
  .webp({quality: 94}).toFile(dir + 'assistant-scenes.webp')
const path = dir + 'assistant-motion.webp'
await sharp(movie, {raw: {width, height: height * count, pageHeight: height, channels: 4}})
  .webp({quality: 89, loop: 0, delay: Array(count).fill(50), effort: 3}).toFile(path)
const info = await sharp(path, {animated: true}).metadata()
assert.equal(info.pageHeight, height)
assert.equal(info.delay.reduce((sum, d) => sum + d), count * 50)
console.log(`${info.pages} encoded frames, ${count * 50} ms`)
