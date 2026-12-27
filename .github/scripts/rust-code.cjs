function rustCode(source, keepLiteral) {
  let result = "";
  const blank = text => text.replace(/[^\n]/g, " ");
  for (let index = 0; index < source.length;) {
    if (source.startsWith("//", index)) {
      const end = source.indexOf("\n", index);
      const next = end < 0 ? source.length : end;
      result += blank(source.slice(index, next));
      index = next;
    } else if (source.startsWith("/*", index)) {
      const start = index;
      index += 2;
      let depth = 1;
      while (index < source.length && depth) {
        if (source.startsWith("/*", index)) { depth++; index += 2; }
        else if (source.startsWith("*/", index)) { depth--; index += 2; }
        else index++;
      }
      result += blank(source.slice(start, index));
    } else {
      const raw = (source[index] === "r" || source[index] === "b") && source.slice(index).match(/^(?:b)?r(#{0,255})"/);
      const character = source[index] === "'" && source.slice(index).match(/^'(?:\\(?:u\{[0-9a-fA-F]+\}|x[0-9a-fA-F]{2}|[^\n])|[^'\\\n])'/);
      if (raw) {
        const end = source.indexOf('"' + raw[1], index + raw[0].length);
        const next = end < 0 ? source.length : end + 1 + raw[1].length;
        result += '"' + blank(source.slice(index + 1, next - 1)) + '"';
        index = next;
      } else if (character) {
        result += "'" + blank(character[0].slice(1, -1)) + "'";
        index += character[0].length;
      } else if (source[index] === '"') {
        const start = index++;
        while (index < source.length) {
          if (source[index] === "\\") index += 2;
          else if (source[index++] === '"') break;
        }
        const literal = source.slice(start, index);
        result += keepLiteral?.(result) ? literal : '"' + blank(literal.slice(1, -1)) + '"';
      } else {
        result += source[index++];
      }
    }
  }
  return result;
}

module.exports = { rustCode };
