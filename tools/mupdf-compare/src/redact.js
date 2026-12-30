// Run by `mutool run`. Usage: redact.js INPUT OUTPUT TERM...
// Redacts every match and prints one line per match: PAGE X0 Y0 X1 Y1
var api = typeof mupdf !== "undefined" ? mupdf.Document : Document;
var doc = api.openDocument(scriptArgs[0]);
var terms = scriptArgs.slice(2);

for (var n = 0; n < doc.countPages(); ++n) {
	var page = doc.loadPage(n);
	var found = false;
	// Not page.search(): in MuPDF 1.27 that always returns nothing.
	var text = page.toStructuredText("");
	terms.forEach(function (term) {
		text.search(term).forEach(function (hit) {
			page.createAnnotation("Redact").setQuadPoints(hit);
			found = true;
			hit.forEach(function (q) {
				print(n + 1,
					Math.min(q[0], q[2], q[4], q[6]), Math.min(q[1], q[3], q[5], q[7]),
					Math.max(q[0], q[2], q[4], q[6]), Math.max(q[1], q[3], q[5], q[7]));
			});
		});
	});
	// false: no black boxes. 2: erase image pixels under the area.
	if (found)
		page.applyRedactions(false, 2);
}
doc.save(scriptArgs[1], "garbage=4,compress");
