// Run by `mutool run`. Usage: redact.js INPUT OUTPUT TERM...
// Redacts every match and prints how many there were.
var m = typeof mupdf !== "undefined" ? mupdf : this;
var doc = m.Document.openDocument(scriptArgs[0]);
var terms = scriptArgs.slice(2);
var matches = 0;

for (var n = 0; n < doc.countPages(); ++n) {
	var page = doc.loadPage(n);
	var found = false;
	// Not page.search(): in MuPDF 1.27 that always returns nothing.
	var text = page.toStructuredText("");
	terms.forEach(function (term) {
		text.search(term).forEach(function (hit) {
			page.createAnnotation("Redact").setQuadPoints(hit);
			found = true;
			++matches;
		});
	});
	// false: no black boxes. 2: erase image pixels under the area.
	if (found)
		page.applyRedactions(false, 2);
}
doc.save(scriptArgs[1], "garbage=4,compress");
print(matches);
