// Run by `mutool run`. Usage: read.js INPUT IMAGE-PREFIX RESOLUTION
//
// Prints for every page, once with everything on it and once with only its own
// content, without annotations and form fields:
//   page NUMBER LAYER
//   CODE ORIGIN-X ORIGIN-Y X0 Y0 X1 Y1      for every character
// (what is printed, not the ActualText that a file can give for it)
// and saves what it looks like as IMAGE-PREFIX-NUMBER-LAYER.pgm.
var m = typeof mupdf !== "undefined" ? mupdf : this;
var doc = m.Document.openDocument(scriptArgs[0]);
var scale = Number(scriptArgs[2]) / 72;

for (var n = 0; n < doc.countPages(); ++n) {
	var page = doc.loadPage(n);
	["all", "content"].forEach(function (layer) {
		var list = page.toDisplayList(layer === "all");
		print("page", n + 1, layer);
		list.toStructuredText("preserve-ligatures,ignore-actualtext").walk({
			onChar: function (c, origin, font, size, q) {
				print(c.codePointAt ? c.codePointAt(0) : c.charCodeAt(0), origin[0], origin[1],
					Math.min(q[0], q[2], q[4], q[6]), Math.min(q[1], q[3], q[5], q[7]),
					Math.max(q[0], q[2], q[4], q[6]), Math.max(q[1], q[3], q[5], q[7]));
			}
		});
		list.toPixmap(m.Matrix.scale(scale, scale), m.ColorSpace.DeviceGray, false)
			.saveAsPNM(scriptArgs[1] + "-" + (n + 1) + "-" + layer + ".pgm");
	});
}
