// Reads the clipboard for clipboard.rs: `types` lists what it holds as MIME
// types, `read TYPE` writes its content of that type to stdout. A name after
// those reads another pasteboard, for the tests.
ObjC.import("AppKit");

const TYPES = {
  "text/plain": "public.utf8-plain-text",
  "image/png": "public.png",
  "image/jpeg": "public.jpeg",
  "image/gif": "com.compuserve.gif",
  "image/webp": "org.webmproject.webp",
};
// What macOS apps copy most images as. Offered as PNG.
const TIFF = "public.tiff";

function run(argv) {
  const listing = argv[0] === "types";
  const name = argv[listing ? 1 : 2];
  const board = name
    ? $.NSPasteboard.pasteboardWithName(name)
    : $.NSPasteboard.generalPasteboard;
  const held = ObjC.deepUnwrap(board.types) || [];

  if (listing) {
    return Object.keys(TYPES)
      .filter((mime) => held.includes(TYPES[mime]) || (mime === "image/png" && held.includes(TIFF)))
      .join("\n");
  }

  const type = TYPES[argv[1]];
  const data = held.includes(type)
    ? board.dataForType(type)
    : $.NSBitmapImageRep.imageRepWithData(
        board.dataForType(TIFF),
      ).representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $.NSDictionary.dictionary);
  $.NSFileHandle.fileHandleWithStandardOutput.writeData(data);
}
