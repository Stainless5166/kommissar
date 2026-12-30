#include "document.h"

#include "pageitem.h"
#include "texts.h"

#include <QFileInfo>
#include <QJsonObject>
#include <QSaveFile>

#include <KLocalizedString>

#include <algorithm>

using namespace Qt::StringLiterals;

namespace {

/** The largest side of a page image that the engine makes. */
constexpr int LargestSide = 6100;
constexpr qint64 BytesPerPixel = 4;

QRectF rectangle(const QJsonValue &area)
{
    const QPointF topLeft(area["x0"_L1].toDouble(), area["y0"_L1].toDouble());
    const QPointF bottomRight(area["x1"_L1].toDouble(), area["y1"_L1].toDouble());
    return {topLeft, bottomRight};
}

QList<int> pagesOf(const QJsonArray &areas)
{
    QList<int> pages;
    for (const QJsonValue area : areas) {
        const int page = area["page"_L1].toInt();
        if (!pages.contains(page)) {
            pages.append(page);
        }
    }
    return pages;
}

QJsonArray joined(const QJsonArray &places)
{
    QJsonArray areas;
    for (const QJsonValue place : places) {
        for (const QJsonValue area : place.toArray()) {
            areas.append(area);
        }
    }
    return areas;
}

/** A text from the document on one line, as the engine marks line breaks. */
QString oneLine(const QString &text)
{
    return text.simplified();
}

bool copyAll(QFile &from, QIODevice &to)
{
    constexpr qint64 step = 1024LL * 1024;
    from.seek(0);
    while (true) {
        const QByteArray bytes = from.read(step);
        if (bytes.isEmpty()) {
            return from.error() == QFileDevice::NoError;
        }
        if (to.write(bytes) != bytes.size()) {
            return false;
        }
    }
}

}

Document::Document(QObject *parent)
    : QObject(parent)
{
}

void Document::open(const QUrl &url)
{
    close();
    m_name = url.fileName();
    m_path = QFileInfo(url.toLocalFile()).canonicalFilePath();
    QFile file(url.toLocalFile());
    m_file = MemoryFile::create();
    if (!url.isLocalFile() || !QFileInfo(m_path).isFile() || !file.open(QIODevice::ReadOnly)) {
        fail(i18nc("@info", "This file cannot be read."));
        return;
    }
    if (!m_file || !copyAll(file, *m_file)) {
        fail(i18nc("@info", "There is not enough memory for the document."));
        return;
    }
    load();
}

void Document::close()
{
    discardResult();
    m_viewer.stop();
    m_scanner.stop();
    m_cleaner.stop();
    m_file.reset();
    m_pixels.reset();
    m_path.clear();
    m_name.clear();
    m_state = State::Empty;
    m_errorText.clear();
    m_pages.clear();
    m_scanning = false;
    m_warnings.clear();
    m_findings = {};
    m_hidden = {};
    m_accepted.clear();
    m_removeUnseenText = true;
    m_additions.clear();
    m_drawQueue.clear();
    m_drawing = false;
    m_cleaning = false;
    m_cleanError.clear();
    m_canUsePictures = false;
    Q_EMIT stateChanged();
    Q_EMIT scanningChanged();
    Q_EMIT cleaningChanged();
    Q_EMIT acceptedChanged();
    updateItems();
}

void Document::load()
{
    m_state = State::Loading;
    m_scanning = true;
    Q_EMIT stateChanged();
    Q_EMIT scanningChanged();

    m_pixels = MemoryFile::create();
    m_viewer.start({MemoryFile::reopen(m_file), m_pixels ? MemoryFile::reopen(m_pixels) : nullptr});
    m_viewer.request(u"open"_s, {}, [this](const WorkerClient::Answer &answer) {
        if (!answer.result.isArray()) {
            fail(m_viewer.state() == WorkerClient::State::Failed ? m_viewer.errorText() : Texts::error(answer.error));
            return;
        }
        m_pages = answer.result.toArray().toVariantList();
        m_state = State::Ready;
        Q_EMIT stateChanged();
    });

    m_scanner.start({MemoryFile::reopen(m_file)});
    const QJsonArray kinds{u"email"_s, u"phone"_s, u"national_insurance"_s, u"nhs_number"_s};
    m_scanner.request(u"scan"_s, {{u"kinds"_s, kinds}}, [this](const WorkerClient::Answer &answer) {
        m_scanning = false;
        if (answer.result.isObject()) {
            readScan(answer.result.toObject());
        } else {
            m_warnings = {i18nc("@info", "The search failed, so nothing is marked. %1", Texts::error(answer.error))};
        }
        m_scanner.stop();
        Q_EMIT scanningChanged();
    });
}

void Document::fail(const QString &text)
{
    m_scanner.stop();
    m_viewer.stop();
    m_scanning = false;
    m_state = State::Failed;
    m_errorText = text;
    Q_EMIT stateChanged();
    Q_EMIT scanningChanged();
}

void Document::readScan(const QJsonObject &scan)
{
    m_findings = scan["findings"_L1].toArray();
    m_hidden = scan["hidden"_L1].toArray();
    m_accepted.fill(true, m_findings.size());

    const QJsonArray notRun = scan["not_run"_L1].toArray();
    if (notRun.contains(u"language"_s)) {
        m_warnings << i18nc("@info",
                            "Names and addresses are not searched for yet. Please read the pages and mark them "
                            "yourself.");
    }
    QList<int> pictures;
    for (const QJsonValue page : scan["pages"_L1].toArray()) {
        if (page["ocr"_L1].toBool()) {
            pictures.append(page["page"_L1].toInt());
        }
    }
    if (!pictures.isEmpty()) {
        m_warnings << i18ncp(
            "@info %2 list of page numbers", "Text in pictures cannot be read yet. Please look at page %2.",
            "Text in pictures cannot be read yet. Please look at pages %2.", pictures.size(), Texts::pages(pictures));
    }
    Q_EMIT acceptedChanged();
    updateItems();
}

void Document::updateItems()
{
    const auto item = [](const QString &section, const QString &title, const QString &kind, const QJsonArray &areas) {
        const QList<int> pages = pagesOf(areas);
        const QString where = pages.isEmpty()
            ? QString()
            : i18ncp("@info %2 list of page numbers", "page %2", "pages %2", pages.size(), Texts::pages(pages));
        QStringList details{kind, where};
        details.removeAll(QString());
        return QVariantMap{
            {u"section"_s, section},
            {u"title"_s, title},
            {u"details"_s, details.join(i18nc("separator between kind and place", " · "))},
            {u"page"_s, pages.isEmpty() ? 0 : pages.constFirst()},
            {u"top"_s, areas.isEmpty() ? 0.0 : areas.first()["y0"_L1].toDouble()},
            {u"finding"_s, -1},
            {u"removable"_s, false},
        };
    };

    m_items.clear();
    for (const Addition &addition : std::as_const(m_additions)) {
        const QString title =
            addition.text.isEmpty() ? i18nc("@item a rectangle on a page", "Marked area") : addition.text;
        const QString count =
            addition.text.isEmpty() ? QString() : i18ncp("@info", "Found once", "Found %1 times", addition.count);
        const QString details =
            !addition.text.isEmpty() && addition.count == 0 ? i18nc("@info", "Not on the pages") : count;
        QVariantMap entry = item(i18nc("@title:group", "Marked by you"), title, details, addition.areas);
        entry[u"removable"_s] = true;
        m_items.append(entry);
    }
    for (int i = 0; i < m_findings.size(); ++i) {
        const QJsonValue finding = m_findings.at(i);
        QVariantMap entry = item(i18nc("@title:group", "Personal data"), oneLine(finding["text"_L1].toString()),
                                 Texts::kind(finding["kind"_L1].toString()), joined(finding["places"_L1].toArray()));
        entry[u"finding"_s] = i;
        m_items.append(entry);
    }
    for (const bool onPages : {true, false}) {
        const QString section =
            onPages ? i18nc("@title:group", "Text you cannot see") : i18nc("@title:group", "Hidden in the file");
        for (const QJsonValue part : std::as_const(m_hidden)) {
            if (part["optional"_L1].toBool() != onPages) {
                continue;
            }
            const QString label = part["label"_L1].toString();
            QString text = oneLine(part["text"_L1].toString());
            if (part["shortened"_L1].toBool()) {
                text += u'…';
            }
            const QString title = label.isEmpty() || text.isEmpty()
                ? label + text
                : i18nc("name of a hidden part and its text", "%1: %2", label, text);
            m_items.append(item(section, title.isEmpty() ? i18nc("@item hidden part without text", "No text") : title,
                                Texts::hidden(part["kind"_L1].toString()), part["areas"_L1].toArray()));
        }
    }
    Q_EMIT itemsChanged();
    updateMarks();
}

void Document::updateMarks()
{
    m_marks.clear();
    int item = 0;
    const auto add = [this, &item](Mark::Kind kind, const QJsonArray &areas, const QStringList &lines) {
        for (qsizetype i = 0; i < areas.size(); ++i) {
            const QJsonValue area = areas.at(i);
            // Without a line for each area it is not known which goes where.
            const QString text = lines.size() == areas.size() ? lines.at(i) : QString();
            m_marks.append(
                {.kind = kind, .page = area["page"_L1].toInt(), .area = rectangle(area), .item = item, .text = text});
        }
        ++item;
    };
    for (const Addition &addition : std::as_const(m_additions)) {
        add(Mark::Kind::Removed, addition.areas, {});
    }
    for (int i = 0; i < m_findings.size(); ++i) {
        // In a clean copy, what is found is still there.
        const bool removed = m_accepted.at(i) && m_check == Check::None;
        add(removed ? Mark::Kind::Removed : Mark::Kind::Kept, joined(m_findings.at(i)["places"_L1].toArray()), {});
    }
    // In the same order as the items.
    for (const bool onPages : {true, false}) {
        for (const QJsonValue part : std::as_const(m_hidden)) {
            if (part["optional"_L1].toBool() == onPages) {
                // Notes and links have an area, but their text is not on the page.
                const QString text = onPages ? part["text"_L1].toString() : QString();
                add(Mark::Kind::Hidden, part["areas"_L1].toArray(), text.split(u'\n', Qt::SkipEmptyParts));
            }
        }
    }
    Q_EMIT marksChanged();
}

void Document::setAccepted(int finding, bool accepted)
{
    if (finding < 0 || finding >= m_accepted.size() || m_accepted.at(finding) == accepted) {
        return;
    }
    m_accepted[finding] = accepted;
    Q_EMIT acceptedChanged();
    updateMarks();
}

void Document::setRemoveUnseenText(bool remove)
{
    if (m_removeUnseenText != remove) {
        m_removeUnseenText = remove;
        Q_EMIT acceptedChanged();
    }
}

void Document::addTerm(const QString &text)
{
    const QString term = text.trimmed();
    const bool known = std::ranges::any_of(m_additions, [&term](const Addition &addition) {
        return addition.text == term;
    });
    if (term.isEmpty() || known || m_state != State::Ready) {
        return;
    }
    m_viewer.request(u"find"_s, {{u"text"_s, term}}, [this, term](const WorkerClient::Answer &answer) {
        if (!answer.result.isObject()) {
            Q_EMIT notice(Texts::error(answer.error));
            return;
        }
        m_additions.append(
            {.text = term, .count = answer.result["count"_L1].toInt(), .areas = answer.result["areas"_L1].toArray()});
        updateItems();
    });
}

void Document::addBox(int page, const QRectF &area)
{
    if (page < 1 || page > m_pages.size()) {
        return;
    }
    const QVariantMap size = m_pages.at(page - 1).toMap();
    const QRectF whole(0, 0, size[u"width"_s].toDouble(), size[u"height"_s].toDouble());
    const QRectF box = area.normalized().intersected(whole);
    // Smaller ones are clicks by mistake.
    if (box.width() < 2 || box.height() < 2) {
        return;
    }
    const QJsonObject json{{u"page"_s, page},
                           {u"x0"_s, box.left()},
                           {u"y0"_s, box.top()},
                           {u"x1"_s, box.right()},
                           {u"y1"_s, box.bottom()}};
    m_additions.append({.text = {}, .count = 0, .areas = {json}});
    updateItems();
}

void Document::removeItem(int item)
{
    if (item >= 0 && item < m_additions.size()) {
        m_additions.removeAt(item);
        updateItems();
    }
}

int Document::itemAt(int page, QPointF point) const
{
    const auto mark = std::ranges::find_if(m_marks, [page, point](const Mark &mark) {
        return mark.page == page && mark.area.contains(point);
    });
    return mark == m_marks.cend() ? -1 : mark->item;
}

QJsonObject Document::job(bool usePictures) const
{
    QJsonArray terms;
    QJsonArray areas;
    for (const Addition &addition : m_additions) {
        if (addition.text.isEmpty()) {
            areas.append(addition.areas.first());
        } else {
            terms.append(addition.text);
        }
    }
    QJsonArray found;
    for (int i = 0; i < m_findings.size(); ++i) {
        if (m_accepted.at(i)) {
            found.append(m_findings.at(i)["text"_L1]);
        }
    }
    return {{u"terms"_s, terms},
            {u"found"_s, found},
            {u"areas"_s, areas},
            {u"hidden_text"_s, m_removeUnseenText && hasUnseenText()},
            {u"flatten"_s, usePictures}};
}

void Document::clean(bool usePictures)
{
    if (m_state != State::Ready || m_scanning || m_cleaning) {
        return;
    }
    discardResult();
    m_cleaning = true;
    m_cleanError.clear();
    m_canUsePictures = false;
    Q_EMIT cleaningChanged();

    const QJsonObject wanted = job(usePictures);
    const auto copy = MemoryFile::create();
    m_cleaner.start({MemoryFile::reopen(m_file), copy ? MemoryFile::reopen(copy) : nullptr});
    m_cleaner.request(u"redact"_s, wanted, [this, copy, wanted](const WorkerClient::Answer &answer) {
        finishCleaning(copy, wanted, answer);
    });
}

void Document::finishCleaning(const MemoryFile::Pointer &copy, const QJsonObject &job,
                              const WorkerClient::Answer &answer)
{
    m_cleaning = false;
    if (answer.result.isObject()) {
        // The copy is looked at like any other document, by engines that do not
        // know what was in the original.
        auto *result = new Document(this);
        result->m_file = copy;
        result->m_path = m_path;
        result->m_name = m_name;
        result->m_report = Texts::report(answer.result.toObject());
        result->load();
        // And at the same time it is searched for everything that had to go.
        result->m_check = Check::Running;
        result->m_cleaner.start({MemoryFile::reopen(copy)});
        result->m_cleaner.request(u"verify"_s, job, [result](const WorkerClient::Answer &check) {
            const QJsonValue leftovers = check.result;
            const bool passed = leftovers.isObject() && leftovers["pages_with_terms"_L1].toArray().isEmpty()
                && leftovers["pages_with_text_in_areas"_L1].toArray().isEmpty()
                && leftovers["terms_in_hidden_data"_L1] == QJsonValue(false)
                && leftovers["has_hidden_parts"_L1] == QJsonValue(false);
            result->m_check = passed ? Check::Passed : Check::Failed;
            Q_EMIT result->checkChanged();
        });
        m_result = result;
        Q_EMIT resultChanged();
    } else {
        m_cleanError = Texts::error(answer.error);
        m_canUsePictures = answer.error["refused"_L1]["kind"_L1].toString() == "page"_L1;
    }
    Q_EMIT cleaningChanged();
}

void Document::discardResult()
{
    if (m_result != nullptr) {
        Document *result = std::exchange(m_result, nullptr);
        Q_EMIT resultChanged();
        result->deleteLater();
    }
}

void Document::save(const QUrl &url)
{
    if (m_check != Check::Passed) {
        return;
    }
    const QString path = url.toLocalFile();
    if (!url.isLocalFile() || (!m_path.isEmpty() && QFileInfo(path).canonicalFilePath() == m_path)) {
        Q_EMIT notice(i18nc("@info", "Please choose another name. The original is never replaced."));
        return;
    }
    QSaveFile file(path);
    if (!file.open(QIODevice::WriteOnly) || !copyAll(*m_file, file) || !file.commit()) {
        Q_EMIT notice(i18nc("@info", "The file could not be saved: %1", file.errorString()));
        return;
    }
    Q_EMIT saved(url);
}

void Document::draw(PageItem *item)
{
    m_drawQueue.removeAll(item);
    m_drawQueue.append(item);
    drawNext();
}

void Document::drawNext()
{
    if (m_drawing || m_state != State::Ready) {
        return;
    }
    // The latest first, because the user is looking at it.
    while (!m_drawQueue.isEmpty()) {
        const QPointer<PageItem> item = m_drawQueue.takeLast();
        if (!item) {
            continue;
        }
        m_drawing = true;
        const QJsonObject wanted{{u"page"_s, item->page()}, {u"width"_s, item->pixelWidth()}};
        m_viewer.request(u"page"_s, wanted, [this, item](const WorkerClient::Answer &answer) {
            m_drawing = false;
            showPage(item, answer);
            drawNext();
        });
        return;
    }
}

void Document::showPage(const QPointer<PageItem> &item, const WorkerClient::Answer &answer)
{
    const int width = answer.result["width"_L1].toInt();
    const int height = answer.result["height"_L1].toInt();
    if (!item) {
        return;
    }
    QImage image;
    // The engine is not trusted, so its numbers are not either.
    if (width > 0 && height > 0 && width <= LargestSide && height <= LargestSide && m_pixels->seek(0)) {
        image = QImage(width, height, QImage::Format_RGBX8888);
        const qint64 size = BytesPerPixel * width * height;
        if (image.isNull() || m_pixels->read(reinterpret_cast<char *>(image.bits()), size) != size) {
            image = {};
        }
    }
    item->setImage(image);
}

Document::State Document::state() const
{
    return m_state;
}

QString Document::errorText() const
{
    return m_errorText;
}

QString Document::name() const
{
    return m_name;
}

QVariantList Document::pages() const
{
    return m_pages;
}

bool Document::isScanning() const
{
    return m_scanning;
}

QStringList Document::warnings() const
{
    return m_warnings;
}

QVariantList Document::items() const
{
    return m_items;
}

QList<bool> Document::accepted() const
{
    return m_accepted;
}

bool Document::hasUnseenText() const
{
    return std::ranges::any_of(m_hidden, [](const QJsonValue &part) {
        return part["optional"_L1].toBool();
    });
}

bool Document::removeUnseenText() const
{
    return m_removeUnseenText;
}

bool Document::isCleaning() const
{
    return m_cleaning;
}

QString Document::cleanError() const
{
    return m_cleanError;
}

bool Document::canUsePictures() const
{
    return m_canUsePictures;
}

Document *Document::result() const
{
    return m_result;
}

QStringList Document::report() const
{
    return m_report;
}

Document::Check Document::check() const
{
    return m_check;
}

const QList<Document::Mark> &Document::marks() const
{
    return m_marks;
}
