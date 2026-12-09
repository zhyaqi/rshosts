import fs from "node:fs";

const [output, ...inputs] = process.argv.slice(2);
if (!output || inputs.length === 0) {
  console.error("usage: node scripts/build-ico.mjs output.ico image.png [...]");
  process.exit(2);
}

const images = inputs.map((path) => {
  const data = fs.readFileSync(path);
  if (data.toString("ascii", 1, 4) !== "PNG") {
    throw new Error(`${path} is not a PNG`);
  }
  return {
    data,
    width: data.readUInt32BE(16),
    height: data.readUInt32BE(20),
  };
});

const header = Buffer.alloc(6);
header.writeUInt16LE(0, 0);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(images.length, 4);

const directory = Buffer.alloc(images.length * 16);
let offset = header.length + directory.length;

images.forEach((image, index) => {
  const entry = index * 16;
  directory.writeUInt8(image.width >= 256 ? 0 : image.width, entry);
  directory.writeUInt8(image.height >= 256 ? 0 : image.height, entry + 1);
  directory.writeUInt8(0, entry + 2);
  directory.writeUInt8(0, entry + 3);
  directory.writeUInt16LE(1, entry + 4);
  directory.writeUInt16LE(32, entry + 6);
  directory.writeUInt32LE(image.data.length, entry + 8);
  directory.writeUInt32LE(offset, entry + 12);
  offset += image.data.length;
});

fs.writeFileSync(output, Buffer.concat([header, directory, ...images.map((image) => image.data)]));
console.log(`${output}: ${images.map((image) => `${image.width}x${image.height}`).join(", ")}`);

