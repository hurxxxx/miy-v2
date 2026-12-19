import { Unzip, UnzipInflate } from "fflate";

// Only inflate the XML needed for a read-only workbook or slide notes. Bound
// actual output, not the untrusted size fields in the ZIP directory.
self.onmessage = ({ data: { bytes, slides } }) => {
  const wanted = slides
    ? /^ppt\/(?:presentation\.xml|_rels\/presentation\.xml\.rels|slides\/_rels\/slide\d+\.xml\.rels|notesSlides\/notesSlide\d+\.xml)$/
    : /^xl\/(?:workbook\.xml|_rels\/workbook\.xml\.rels|sharedStrings\.xml|worksheets\/sheet\d+\.xml)$/;
  let count = 0,
    size = 0;
  const entries = Object.create(null);
  try {
    const zip = new Unzip((file) => {
      if (++count > 6000 || file.name.length > 1024) throw Error();
      if (!wanted.test(file.name)) return;
      if (Object.hasOwn(entries, file.name) || Object.keys(entries).length >= 300) throw Error();
      const decoder = new TextDecoder("utf-8", { fatal: true });
      entries[file.name] = "";
      file.ondata = (error, data, final) => {
        if (error || (size += data.byteLength) > 16 * 1024 * 1024) throw Error();
        entries[file.name] += decoder.decode(data, { stream: !final });
      };
      file.start();
    });
    zip.register(UnzipInflate);
    const data = new Uint8Array(bytes);
    for (let i = 0; i < data.length; i += 8192) {
      zip.push(data.subarray(i, i + 8192), i + 8192 >= data.length);
    }
    postMessage(entries);
  } catch {
    postMessage(null);
  }
};
