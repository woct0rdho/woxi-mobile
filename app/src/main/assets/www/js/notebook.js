// Notebook file format: Jupyter's .ipynb, nbformat 4.5.
//
// The writer stays inside the standard fields: code cells, stable cell ids, source,
// execution_count, standard execute_result/stream outputs, and the standard ipywidgets
// metadata for a Manipulate panel. Interactive plots carry two Woxi MIME types:
// `application/vnd.woxi.plot` for 2D plot metadata, scene and samples (beside the standard
// SVG), and `application/vnd.woxi.plot3d` for 3D scenes (paired with a `-Graphics3D-`
// `text/plain` fallback for Jupyter viewers). The filename is the notebook title.
//
// The reader is deliberately tolerant: it accepts a foreign notebook's code cells and
// standard text/SVG/stream outputs, and a saved ipywidgets model graph. Opening a file
// does not evaluate it. Inputs and outputs are restored as they were last saved. The
// interpreter session is rebuilt separately, on demand.
//
// A result is an `execute_result` carrying `text/plain` and, when the engine typeset it,
// `application/mathml+xml`. A 2D plot is an `execute_result` with the SVG, an empty `text/plain`,
// and (when interactive) `application/vnd.woxi.plot` carrying its plot metadata, scene, and samples.
// A 3D scene is an `execute_result` with `application/vnd.woxi.plot3d` and `text/plain: ["-Graphics3D-"]`.
// A sound is an `execute_result` carrying its standard `audio/...` MIME bundle (base64 text, empty text/plain).
// A MusicScore keeps its SVG in `image/svg+xml` and its embedded audio in an `audio/...` MIME entry alongside it.
// Printed text is a stdout stream. Warnings and errors are stderr streams, errors prefixed
// with "Error: ". A Manipulate panel adds the standard widget-view MIME plus its state in
// `metadata.widgets`. Its ordinary SVG/MathML/3D/text output is the fallback for readers without
// ipywidgets.

import {
  executionCounts,
  isEvaluated,
  isValidCellId,
  newCellId,
  uniqueCellId,
} from "./notebook-model.js";
import * as WoxiWidgets from "./widgets.js";

const NBFORMAT = 4;
const NBFORMAT_MINOR = 5;

// From kernelspec/woxi/kernel.json in ad-si/Woxi.
const KERNELSPEC = {
  display_name: "Woxi (Wolfram Language)",
  language: "wolfram",
  name: "woxi",
};

// From the language_info of Woxi's kernel_info reply. Its `version` is left out: the
// engine does not report the Woxi version it embeds, and a stale copy would be worse
// than none.
const LANGUAGE_INFO = {
  name: "wolfram",
  mimetype: "application/vnd.wolfram.mathematica",
  file_extension: ".wls",
  pygments_lexer: "mathematica",
  codemirror_mode: "mathematica",
  nbconvert_exporter: "text",
};

// One entry per line, each keeping its newline. Empty text is a single empty string,
// which is what Woxi's writer emits too.
function splitLines(text) {
  const value = text === undefined || text === null ? "" : String(text);
  if (!value) return [""];
  const lines = value.split("\n");
  const out = [];
  for (let i = 0; i < lines.length; i++) {
    out.push(i < lines.length - 1 ? lines[i] + "\n" : lines[i]);
  }
  return out;
}

function joinLines(value) {
  if (typeof value === "string") return value;
  return Array.isArray(value) ? value.join("") : "";
}

function stream(name, text) {
  let value = String(text === undefined || text === null ? "" : text);
  if (value && value.charAt(value.length - 1) !== "\n") value += "\n";
  return { output_type: "stream", name: name, text: splitLines(value) };
}

function executeResult(data, executionCount) {
  return {
    output_type: "execute_result",
    execution_count: executionCount,
    data: data,
    metadata: {},
  };
}

// The outputs of an evaluated entry: the engine items `evaluation.js` keeps, mapped to
// the MIME bundle a Jupyter front end reads. `views` comes from `widgets.build`. An item
// without a supported widget graph keeps only its ordinary SVG/text.
function outputsFor(entry, executionCount, views, entryIndex) {
  if (!entry || !Array.isArray(entry.items) || !entry.items.length) return [];
  const items = entry.items;
  const out = [];
  for (let i = 0; i < items.length; i++) {
    const item = items[i];
    if (!item || typeof item !== "object") continue;
    switch (item.type) {
      case "text": {
        const data = { "text/plain": splitLines(item.text) };
        if (item.mathml) data["application/mathml+xml"] = splitLines(item.mathml);
        out.push(executeResult(data, executionCount));
        break;
      }
      case "graphics":
        if (item.plot3d) {
          out.push(
            executeResult(
              {
                "application/vnd.woxi.plot3d": item.plot3d,
                "text/plain": ["-Graphics3D-"],
              },
              executionCount
            )
          );
        } else if (item.svg) {
          const data = { "image/svg+xml": splitLines(item.svg), "text/plain": [""] };
          if (item.plot) {
            data["application/vnd.woxi.plot"] = {
              plot: item.plot,
              data: item.data && typeof item.data === "object" ? item.data : null,
            };
          }
          if (item.audio) {
            data[item.mime || "audio/wav"] = splitLines(item.audio);
          }
          out.push(executeResult(data, executionCount));
        }
        break;
      case "sound": {
        const data = { [item.mime || "audio/wav"]: splitLines(item.audio || "") };
        data["text/plain"] = item.label ? splitLines(item.label) : [""];
        out.push(executeResult(data, executionCount));
        break;
      }
      case "manipulate": {
        const view = WoxiWidgets.viewOf(entry, i, item);
        if (!view || (!view.svg && !view.mathml && !view.plot3d && !view.text)) break;
        const data = {
          "text/plain": view.plot3d ? ["-Graphics3D-"] : splitLines(view.text || ""),
        };
        if (view.plot3d) data["application/vnd.woxi.plot3d"] = view.plot3d;
        if (view.mathml) data["application/mathml+xml"] = splitLines(view.mathml);
        if (view.svg) data["image/svg+xml"] = splitLines(view.svg);
        const root = views && views[entryIndex + ":" + i];
        if (root) {
          data[WoxiWidgets.VIEW_MIME] = {
            version_major: WoxiWidgets.VERSION_MAJOR,
            version_minor: WoxiWidgets.VERSION_MINOR,
            model_id: root,
          };
        }
        out.push(executeResult(data, executionCount));
        break;
      }
      case "print":
        out.push(stream("stdout", item.text));
        break;
      case "warning":
        out.push(stream("stderr", item.text));
        break;
      case "error":
        out.push(stream("stderr", "Error: " + String(item.text || "")));
        break;
      default:
        break;
    }
  }
  return out;
}

// One serialized code cell per entry object, reused while the entry's source, items,
// count and id are unchanged. Most autosaves follow a small text edit, an insertion or a
// deletion while the cells' outputs (potentially megabytes of SVG or plot JSON) stay the
// same. Re-stringifying all of them on every debounce would block the page.
const cellJsonCache = new WeakMap();
const repairedCellIds = new WeakMap();

function serializedCell(entry, index, cellId, count, evaluated, views) {
  const input = entry.input || "";
  const items = entry.items || null;
  const widgets = entry.widgets || null;
  const cache = typeof entry === "object" ? cellJsonCache.get(entry) : undefined;
  if (
    cache &&
    cache.input === input &&
    cache.items === items &&
    cache.widgets === widgets &&
    cache.executionCount === entry.executionCount &&
    cache.cellId === cellId &&
    cache.evaluated === evaluated &&
    cache.count === count
  ) {
    return cache.json;
  }
  const json = JSON.stringify({
    cell_type: "code",
    execution_count: count,
    id: cellId,
    metadata: {},
    source: splitLines(input),
    outputs: evaluated ? outputsFor(entry, count, views, index) : [],
  });
  if (typeof entry === "object") {
    cellJsonCache.set(entry, {
      input,
      items,
      widgets,
      executionCount: entry.executionCount,
      cellId,
      evaluated,
      count,
      json,
    });
  }
  return json;
}

function serialize(notebook) {
  const entries = notebook && notebook.entries ? notebook.entries : [];
  // Repair missing or duplicate ids into a local array (remembered per entry object in a
  // WeakMap) so serialization never mutates live entries while keeping ids and cache keys
  // stable across repeated saves.
  const cellIds = [];
  const usedIds = new Set();
  for (let i = 0; i < entries.length; i += 1) {
    const entry = entries[i] || {};
    const cached = typeof entry === "object" ? repairedCellIds.get(entry) : null;
    const candidate =
      isValidCellId(entry.cellId) && !usedIds.has(entry.cellId) ? entry.cellId : cached;
    const cellId = uniqueCellId(candidate, usedIds);
    if (typeof entry === "object" && entry.cellId !== cellId) repairedCellIds.set(entry, cellId);
    usedIds.add(cellId);
    cellIds.push(cellId);
  }
  const widgets = WoxiWidgets.build(entries, cellIds);
  const counts = executionCounts(entries);
  const cells = [];
  for (let i = 0; i < entries.length; i++) {
    const entry = entries[i] || {};
    cells.push(serializedCell(entry, i, cellIds[i], counts[i], isEvaluated(entry), widgets.views));
  }
  const metadata = {
    kernelspec: KERNELSPEC,
    language_info: LANGUAGE_INFO,
  };
  if (widgets.state) {
    metadata.widgets = {};
    metadata.widgets[WoxiWidgets.STATE_MIME] = widgets.state;
  }
  // Compact JSON: no indent, so the file and the string handed to the native writer are
  // smaller and the per-entry cached cell strings can be joined without re-stringifying.
  return (
    '{"nbformat":' +
    NBFORMAT +
    ',"nbformat_minor":' +
    NBFORMAT_MINOR +
    ',"metadata":' +
    JSON.stringify(metadata) +
    ',"cells":[' +
    cells.join(",") +
    "]}"
  );
}

function outputToItems(output, models, input) {
  if (!output || typeof output !== "object") return [];
  if (output.output_type === "stream") {
    const text = joinLines(output.text);
    if (!text) return [];
    if (output.name === "stderr") {
      if (text.indexOf("Error: ") === 0) {
        return [{ type: "error", text: text.slice("Error: ".length).replace(/\n$/, "") }];
      }
      return [{ type: "warning", text: text.replace(/\n$/, "") }];
    }
    return [{ type: "print", text: text.replace(/\n$/, "") }];
  }
  if (output.output_type === "error") {
    const trace = joinLines(output.traceback).trim();
    const text = trace || [output.ename, output.evalue].filter(Boolean).join(": ");
    return text ? [{ type: "error", text: text }] : [];
  }
  if (output.output_type !== "execute_result" && output.output_type !== "display_data") {
    return [];
  }
  const data = output.data || {};
  const widgetView = data[WoxiWidgets.VIEW_MIME];
  if (widgetView && typeof widgetView === "object" && models) {
    const panel = WoxiWidgets.panel(models, widgetView.model_id);
    const body = WoxiWidgets.manipulateBody(input);
    if (panel && body) {
      const initial = Object.assign({}, panel.initial);
      const mathml = joinLines(data["application/mathml+xml"]);
      const plain = joinLines(data["text/plain"]);
      const plot3d = data["application/vnd.woxi.plot3d"];
      if (plot3d && typeof plot3d === "object") initial.plot3d = plot3d;
      if (mathml && !initial.mathml) initial.mathml = mathml;
      if (plain && initial.text === undefined) initial.text = plain;
      return [
        {
          type: "manipulate",
          body: body,
          controls: panel.controls,
          initial: initial,
        },
      ];
    }
  }
  const text = joinLines(data["text/plain"]);
  const mathml = joinLines(data["application/mathml+xml"]);
  const svg = joinLines(data["image/svg+xml"]);
  const plot3d = data["application/vnd.woxi.plot3d"];
  if (plot3d && typeof plot3d === "object") return [{ type: "graphics", plot3d: plot3d }];
  const plot2d = data["application/vnd.woxi.plot"];
  let audioMime = null;
  for (const key of Object.keys(data)) {
    if (/^audio\//.test(key) && typeof data[key] !== "undefined") {
      audioMime = key;
      break;
    }
  }
  const audio = audioMime ? joinLines(data[audioMime]) : "";
  if (mathml && !audioMime) {
    return [{ type: "text", text: text, mathml: mathml }];
  }
  if (svg) {
    const item = { type: "graphics", svg: svg };
    if (audioMime) {
      item.audio = audio;
      item.mime = audioMime;
    }
    if (plot2d && typeof plot2d === "object" && plot2d.plot) {
      item.plot = plot2d.plot;
      item.data = plot2d.data && typeof plot2d.data === "object" ? plot2d.data : null;
    }
    return [item];
  }
  if (audioMime) {
    return [{ type: "sound", audio: audio, mime: audioMime, label: text || undefined }];
  }
  if (text) return [{ type: "text", text: text }];
  return [];
}

function itemsFromOutputs(outputs, models, input) {
  const items = [];
  if (!Array.isArray(outputs)) return items;
  for (let i = 0; i < outputs.length; i += 1) {
    const produced = outputToItems(outputs[i], models, input);
    for (let j = 0; j < produced.length; j += 1) items.push(produced[j]);
  }
  return items;
}

function parse(text) {
  const data = JSON.parse(text);
  if (!data || typeof data !== "object" || Number(data.nbformat) !== NBFORMAT) {
    throw new Error("not a Jupyter notebook (nbformat 4 expected)");
  }
  if (!Array.isArray(data.cells)) {
    throw new Error("notebook has no cells");
  }
  const metadata = data.metadata || {};
  const models = WoxiWidgets.stateFromMetadata(metadata);
  const entries = [];
  const ids = new Set();
  let skippedCells = 0;
  for (let i = 0; i < data.cells.length; i++) {
    const cell = data.cells[i];
    if (!cell || typeof cell !== "object") continue;
    if (cell.cell_type !== "code") {
      skippedCells += 1;
      continue;
    }
    const input = joinLines(cell.source);
    const id = uniqueCellId(cell.id, ids);
    ids.add(id);
    const count = Number.isInteger(cell.execution_count) ? cell.execution_count : null;
    const items = itemsFromOutputs(cell.outputs, models, input);
    entries.push({
      input: input,
      cellId: id,
      executionCount: count,
      items: items,
    });
  }
  if (!entries.length) {
    entries.push({
      input: "",
      cellId: newCellId(),
      executionCount: null,
      items: [],
    });
  }
  return {
    entries: entries,
    skippedCells: skippedCells,
  };
}

export { itemsFromOutputs, NBFORMAT, NBFORMAT_MINOR, parse, serialize };
