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

/** What the user waits for, and what runs next to it and can be cancelled. */
constexpr int ShortLimit = 60 * 1000;
constexpr int LongLimit = 15 * 60 * 1000;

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
    m_viewer.setAnswerLimit(ShortLimit);
    m_scanner.setAnswerLimit(LongLimit);
    m_cleaner.setAnswerLimit(LongLimit);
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
    m_scanned = false;
    m_warnings.clear();
    m_targets.clear();
    m_groups.clear();
    m_boxes = {};
    m_hidden = {};
    m_removeUnseenText = true;
    m_drawQueue.clear();
    m_drawing = false;
    m_selecting = false;
    clearSelection();
    m_cleaning = false;
    m_cleanError.clear();
    m_canUsePictures = false;
    Q_EMIT stateChanged();
    Q_EMIT scanningChanged();
    Q_EMIT cleaningChanged();
    updateItems();
}

void Document::load()
{
    m_state = State::Loading;
    m_scanning = true;
    Q_EMIT stateChanged();
    Q_EMIT scanningChanged();

    startViewer();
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
            m_scanned = true;
            readScan(answer.result.toObject());
        } else {
            const QString reason =
                m_scanner.state() == WorkerClient::State::Failed ? m_scanner.errorText() : Texts::error(answer.error);
            m_warnings = {i18nc("@info", "The search failed, so nothing is marked. %1", reason)};
        }
        m_scanner.stop();
        Q_EMIT scanningChanged();
    });
}

void Document::startViewer()
{
    m_pixels = MemoryFile::create();
    m_viewer.start({MemoryFile::reopen(m_file), m_pixels ? MemoryFile::reopen(m_pixels) : nullptr});
}

void Document::reviveViewer()
{
    if (m_state == State::Ready && m_viewer.state() == WorkerClient::State::Failed) {
        startViewer();
    }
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
    m_hidden = scan["hidden"_L1].toArray();
    // What the user typed while the scan ran is already there.
    const int first = static_cast<int>(m_targets.size());
    const QJsonArray findings = scan["findings"_L1].toArray();
    for (const QJsonValue finding : findings) {
        Target target;
        target.text = finding["text"_L1].toString();
        target.kind = finding["kind"_L1].toString();
        for (const QJsonValue place : finding["places"_L1].toArray()) {
            target.places.append(place.toArray());
        }
        // Everything that is found goes, unless the user says otherwise.
        target.ticked.fill(true, target.places.size());
        m_targets.append(target);
    }
    for (const QJsonValue entity : scan["entities"_L1].toArray()) {
        Group group;
        group.name = entity["name"_L1].toString();
        for (const QJsonValue name : entity["shared_by"_L1].toArray()) {
            group.sharedBy.append(name.toString());
        }
        for (const QJsonValue finding : entity["findings"_L1].toArray()) {
            const int index = finding.toInt(-1);
            if (index >= 0 && index < findings.size()) {
                group.targets.append(first + index);
            }
        }
        if (!group.targets.isEmpty()) {
            m_groups.append(group);
        }
    }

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
    updateItems();
}

QList<int> Document::targetsOf(const Row &row) const
{
    switch (row.kind) {
    case Row::Kind::Group:
        return m_groups.at(row.index).targets;
    case Row::Kind::Target:
    case Row::Kind::Place:
        return {row.index};
    case Row::Kind::Box:
    case Row::Kind::Hidden:
        break;
    }
    return {};
}

Qt::CheckState Document::tickOf(const Row &row) const
{
    int ticked = 0;
    int all = 0;
    if (row.kind == Row::Kind::Place) {
        return m_targets.at(row.index).ticked.at(row.place) ? Qt::Checked : Qt::Unchecked;
    }
    for (const int index : targetsOf(row)) {
        const QList<bool> &places = m_targets.at(index).ticked;
        ticked += static_cast<int>(places.count(true));
        all += static_cast<int>(places.size());
    }
    if (ticked == 0) {
        return Qt::Unchecked;
    }
    return ticked == all ? Qt::Checked : Qt::PartiallyChecked;
}

void Document::updateTicks()
{
    QList<int> ticks;
    for (const Row &row : std::as_const(m_rows)) {
        ticks.append(tickOf(row));
    }
    m_ticks = ticks;
    Q_EMIT ticksChanged();
}

namespace {

/** The common entries of all items. */
QVariantMap listItem(const QString &section, const QString &title, const QStringList &details, const QJsonArray &areas)
{
    const QList<int> pages = pagesOf(areas);
    QStringList all = details;
    if (!pages.isEmpty()) {
        all << i18ncp("@info %2 list of page numbers", "page %2", "pages %2", pages.size(), Texts::pages(pages));
    }
    all.removeAll(QString());
    return {
        {u"section"_s, section},
        {u"title"_s, title},
        {u"details"_s, all.join(i18nc("separator between kind and place", " · "))},
        {u"page"_s, pages.isEmpty() ? 0 : pages.constFirst()},
        {u"top"_s, areas.isEmpty() ? 0.0 : areas.first()["y0"_L1].toDouble()},
        {u"depth"_s, 0},
        {u"tickable"_s, false},
        {u"removable"_s, false},
        {u"expandable"_s, false},
        {u"expanded"_s, false},
        {u"part"_s, -1},
    };
}

/** Which characters stay, counted as the engine does. */
QJsonArray keptCharacters(const QString &text, Document::Part part)
{
    QJsonArray initials;
    bool inWord = false;
    int index = 0;
    const QList<uint> characters = text.toUcs4();
    for (const uint character : characters) {
        const bool belongs = QChar::isLetterOrNumber(character) || QChar::isMark(character);
        if (belongs && !inWord) {
            initials.append(index);
        }
        inWord = belongs;
        ++index;
    }
    switch (part) {
    case Document::Part::Initials:
        return initials;
    case Document::Part::LastInitial:
        return initials.isEmpty() ? QJsonArray() : QJsonArray{initials.last()};
    case Document::Part::Nothing:
        break;
    }
    return {};
}

}

void Document::addTarget(int index, const QString &section, int depth)
{
    const Target &target = m_targets.at(index);
    QJsonArray areas;
    for (const QJsonArray &place : target.places) {
        for (const QJsonValue area : place) {
            areas.append(area);
        }
    }
    QStringList details;
    if (!target.typed) {
        details << Texts::kind(target.kind);
    }
    if (target.places.isEmpty()) {
        details << i18nc("@info", "Not on the pages");
    } else if (target.typed || target.places.size() > 1) {
        details << i18ncp("@info", "Found once", "Found %1 times", target.places.size());
    }
    if (target.part != Part::Nothing) {
        details << i18nc("@info", "initial stays");
    }
    QVariantMap entry = listItem(section, oneLine(target.text), details, areas);
    entry[u"depth"_s] = depth;
    entry[u"tickable"_s] = !target.places.isEmpty();
    entry[u"removable"_s] = target.typed;
    entry[u"expandable"_s] = target.places.size() > 1;
    entry[u"expanded"_s] = target.expanded;
    entry[u"part"_s] = static_cast<int>(target.part);
    m_items.append(entry);
    m_rows.append({.kind = Row::Kind::Target, .index = index, .place = 0});
    if (!target.expanded) {
        return;
    }
    for (int i = 0; i < target.places.size(); ++i) {
        QVariantMap place = listItem(section, i18nc("@item one of several places of a text", "Place %1", i + 1), {},
                                     target.places.at(i));
        place[u"depth"_s] = depth + 1;
        place[u"tickable"_s] = true;
        m_items.append(place);
        m_rows.append({.kind = Row::Kind::Place, .index = index, .place = i});
    }
}

void Document::updateItems()
{
    m_items.clear();
    m_rows.clear();
    const QString mine = i18nc("@title:group", "Marked by you");
    for (int i = 0; i < m_targets.size(); ++i) {
        if (m_targets.at(i).typed) {
            addTarget(i, mine, 0);
        }
    }
    for (int i = 0; i < m_boxes.size(); ++i) {
        QVariantMap entry = listItem(mine, i18nc("@item a rectangle on a page", "Marked area"), {}, {m_boxes.at(i)});
        entry[u"removable"_s] = true;
        m_items.append(entry);
        m_rows.append({.kind = Row::Kind::Box, .index = i, .place = 0});
    }

    // Persons and organisations first, then what belongs to none or to several.
    for (const bool named : {true, false}) {
        const QString section =
            named ? i18nc("@title:group", "People and organisations") : i18nc("@title:group", "Personal data");
        for (int i = 0; i < m_groups.size(); ++i) {
            const Group &group = m_groups.at(i);
            if (group.name.isEmpty() == named) {
                continue;
            }
            const bool isShared = !group.sharedBy.isEmpty();
            if (named || isShared || group.targets.size() > 1) {
                const QString title =
                    named ? oneLine(group.name) : oneLine(m_targets.at(group.targets.constFirst()).text);
                const QString details = isShared
                    ? i18nc("@info %1 list of names", "Shared by %1",
                            group.sharedBy.join(i18nc("separator in a list of names", ", ")))
                    : i18ncp("@info", "%1 detail", "%1 details", group.targets.size());
                QVariantMap entry = listItem(section, title, {details}, {});
                entry[u"tickable"_s] = true;
                entry[u"expandable"_s] = true;
                entry[u"expanded"_s] = group.expanded;
                m_items.append(entry);
                m_rows.append({.kind = Row::Kind::Group, .index = i, .place = 0});
                if (group.expanded) {
                    for (const int target : group.targets) {
                        addTarget(target, section, 1);
                    }
                }
            } else {
                addTarget(group.targets.constFirst(), section, 0);
            }
        }
    }

    for (const bool onPages : {true, false}) {
        const QString section =
            onPages ? i18nc("@title:group", "Text you cannot see") : i18nc("@title:group", "Hidden in the file");
        for (int i = 0; i < m_hidden.size(); ++i) {
            const QJsonValue part = m_hidden.at(i);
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
            m_items.append(listItem(section,
                                    title.isEmpty() ? i18nc("@item hidden part without text", "No text") : title,
                                    {Texts::hidden(part["kind"_L1].toString())}, part["areas"_L1].toArray()));
            m_rows.append({.kind = Row::Kind::Hidden, .index = i, .place = 0});
        }
    }
    updateTicks();
    Q_EMIT itemsChanged();
    updateMarks();
}

bool Document::isProtected(const Target &target, int place) const
{
    // The same rules as in the engine: a choice for single places is only
    // overruled by another one.
    const auto isPlaced = [](const Target &one) {
        return one.ticked.contains(true) && one.ticked.contains(false);
    };
    const auto isInside = [](const QJsonArray &inner, const QJsonArray &outer) {
        return std::ranges::all_of(inner, [&outer](const QJsonValue &part) {
            return std::ranges::any_of(outer, [&part](const QJsonValue &around) {
                // Characters of one line can differ a little in height.
                const QRectF whole = rectangle(around).adjusted(-0.5, -0.5, 0.5, 0.5);
                return around["page"_L1] == part["page"_L1] && whole.contains(rectangle(part));
            });
        });
    };
    return std::ranges::any_of(m_targets, [&](const Target &other) {
        if (other.text.size() <= target.text.size() || (isPlaced(target) && !isPlaced(other))) {
            return false;
        }
        for (int i = 0; i < other.places.size(); ++i) {
            if (!other.ticked.at(i) && isInside(target.places.at(place), other.places.at(i))) {
                return true;
            }
        }
        return false;
    });
}

void Document::updateMarks()
{
    // The most exact item for each text and place that is in the list.
    QHash<int, int> rowOfTarget;
    QHash<std::pair<int, int>, int> rowOfPlace;
    QHash<int, int> rowOfBox;
    QHash<int, int> rowOfHidden;
    for (int i = 0; i < m_rows.size(); ++i) {
        const Row &row = m_rows.at(i);
        switch (row.kind) {
        case Row::Kind::Group:
            for (const int target : m_groups.at(row.index).targets) {
                rowOfTarget.insert(target, i);
            }
            break;
        case Row::Kind::Target:
            rowOfTarget.insert(row.index, i);
            break;
        case Row::Kind::Place:
            rowOfPlace.insert({row.index, row.place}, i);
            break;
        case Row::Kind::Box:
            rowOfBox.insert(row.index, i);
            break;
        case Row::Kind::Hidden:
            rowOfHidden.insert(row.index, i);
            break;
        }
    }

    m_marks.clear();
    const auto add = [this](Mark::Kind kind, const QJsonArray &areas, int target, int item, const QStringList &lines) {
        for (qsizetype i = 0; i < areas.size(); ++i) {
            const QJsonValue area = areas.at(i);
            // Without a line for each area it is not known which goes where.
            const QString text = lines.size() == areas.size() ? lines.at(i) : QString();
            m_marks.append({.kind = kind,
                            .page = area["page"_L1].toInt(),
                            .area = rectangle(area),
                            .target = target,
                            .item = item,
                            .text = text});
        }
    };
    for (int i = 0; i < m_boxes.size(); ++i) {
        add(Mark::Kind::Removed, {m_boxes.at(i)}, -1, rowOfBox.value(i, -1), {});
    }
    for (int i = 0; i < m_targets.size(); ++i) {
        const Target &target = m_targets.at(i);
        for (int place = 0; place < target.places.size(); ++place) {
            // In a clean copy, what is found is still there.
            const bool removed = target.ticked.at(place) && m_check == Check::None && !isProtected(target, place);
            const int item = rowOfPlace.value({i, place}, rowOfTarget.value(i, -1));
            add(removed ? Mark::Kind::Removed : Mark::Kind::Kept, target.places.at(place), i, item, {});
        }
    }
    for (int i = 0; i < m_hidden.size(); ++i) {
        const QJsonValue part = m_hidden.at(i);
        // Notes and links have an area, but their text is not on the page.
        const QString text = part["optional"_L1].toBool() ? part["text"_L1].toString() : QString();
        add(Mark::Kind::Hidden, part["areas"_L1].toArray(), -1, rowOfHidden.value(i, -1),
            text.split(u'\n', Qt::SkipEmptyParts));
    }
    Q_EMIT marksChanged();
}

void Document::setTicked(int item, bool ticked)
{
    if (item < 0 || item >= m_rows.size()) {
        return;
    }
    const Row row = m_rows.at(item);
    for (const int index : targetsOf(row)) {
        QList<bool> &places = m_targets[index].ticked;
        if (row.kind == Row::Kind::Place) {
            places[row.place] = ticked;
        } else {
            places.fill(ticked);
        }
    }
    updateTicks();
    updateMarks();
}

void Document::setExpanded(int item, bool expanded)
{
    if (item < 0 || item >= m_rows.size()) {
        return;
    }
    const Row row = m_rows.at(item);
    if (row.kind == Row::Kind::Group) {
        m_groups[row.index].expanded = expanded;
    } else if (row.kind == Row::Kind::Target) {
        m_targets[row.index].expanded = expanded;
    }
    updateItems();
}

void Document::setPart(int item, Part part)
{
    if (item < 0 || item >= m_rows.size()) {
        return;
    }
    for (const int index : targetsOf(m_rows.at(item))) {
        m_targets[index].part = part;
    }
    updateItems();
}

void Document::setRemoveUnseenText(bool remove)
{
    if (m_removeUnseenText != remove) {
        m_removeUnseenText = remove;
        Q_EMIT ticksChanged();
    }
}

void Document::addTerm(const QString &text)
{
    const QString term = text.trimmed();
    const bool known = std::ranges::any_of(m_targets, [&term](const Target &target) {
        return target.typed && target.text == term;
    });
    if (term.isEmpty() || known || m_state != State::Ready) {
        return;
    }
    findTerm(term, {});
}

void Document::findTerm(const QString &term, const QJsonArray &areas)
{
    const auto isWanted = [areas](const QJsonArray &place) {
        return areas.isEmpty() || std::ranges::any_of(place, [&areas](const QJsonValue &part) {
                   return std::ranges::any_of(areas, [&part](const QJsonValue &area) {
                       return area["page"_L1] == part["page"_L1] && rectangle(area).contains(rectangle(part).center());
                   });
               });
    };
    m_viewer.request(u"find"_s, {{u"text"_s, term}}, [this, term, areas, isWanted](const WorkerClient::Answer &answer) {
        reviveViewer();
        const QJsonArray places = answer.result["places"_L1].toArray();
        const bool found = std::ranges::any_of(places, [&isWanted](const QJsonValue &place) {
            return isWanted(place.toArray());
        });
        if (!areas.isEmpty() && !found) {
            // Signs without letters, or ones that nobody can read.
            for (const QJsonValue area : areas) {
                m_boxes.append(area);
            }
            updateItems();
            return;
        }
        if (!answer.result.isObject()) {
            Q_EMIT notice(Texts::error(answer.error));
            return;
        }
        const auto known = std::ranges::find_if(m_targets, [&term](const Target &target) {
            return target.typed && target.text == term;
        });
        if (known != m_targets.end()) {
            for (int i = 0; i < known->places.size(); ++i) {
                known->ticked[i] = known->ticked.at(i) || isWanted(known->places.at(i));
            }
            updateItems();
            return;
        }
        Target target;
        target.text = term;
        target.typed = true;
        for (const QJsonValue place : places) {
            target.places.append(place.toArray());
            target.ticked.append(isWanted(place.toArray()));
        }
        m_targets.append(target);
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
    m_boxes.append(json);
    updateItems();
}

void Document::removeItem(int item)
{
    if (item < 0 || item >= m_rows.size()) {
        return;
    }
    const Row row = m_rows.at(item);
    if (row.kind == Row::Kind::Box) {
        m_boxes.removeAt(row.index);
    } else if (row.kind == Row::Kind::Target && m_targets.at(row.index).typed) {
        m_targets.removeAt(row.index);
        for (Group &group : m_groups) {
            for (int &target : group.targets) {
                target -= target > row.index ? 1 : 0;
            }
        }
    }
    updateItems();
}

int Document::itemAt(int page, QPointF point) const
{
    const auto mark = std::ranges::find_if(m_marks, [page, point](const Mark &mark) {
        return mark.page == page && mark.area.contains(point);
    });
    return mark == m_marks.cend() ? -1 : mark->item;
}

void Document::select(int page, QPointF from, QPointF to)
{
    const auto point = [](QPointF p) {
        return QJsonObject{{u"x"_s, p.x()}, {u"y"_s, p.y()}};
    };
    m_nextSelection = {{u"page"_s, page}, {u"from"_s, point(from)}, {u"to"_s, point(to)}};
    m_keepSelection = true;
    askForSelection();
}

void Document::askForSelection()
{
    // One at a time, because the mouse moves faster than any engine.
    if (m_selecting || m_nextSelection.isEmpty() || m_state != State::Ready) {
        return;
    }
    m_selecting = true;
    m_viewer.request(u"select"_s, std::exchange(m_nextSelection, {}), [this](const WorkerClient::Answer &answer) {
        m_selecting = false;
        if (m_keepSelection) {
            setSelection(answer.result);
        }
        reviveViewer();
        askForSelection();
    });
}

void Document::setSelection(const QJsonValue &selection)
{
    m_selectedText = selection["text"_L1].toString();
    m_selectedAreas = selection["areas"_L1].toArray();
    Q_EMIT selectionChanged();
}

void Document::clearSelection()
{
    m_nextSelection = {};
    m_keepSelection = false;
    setSelection(QJsonValue::Undefined);
}

void Document::removeSelection(bool everywhere)
{
    const QString text = m_selectedText;
    const QJsonArray areas = m_selectedAreas;
    clearSelection();
    if (!text.isEmpty() && !areas.isEmpty()) {
        findTerm(text, everywhere ? QJsonArray() : areas);
    }
}

void Document::cancel()
{
    if (m_state == State::Loading) {
        close();
        return;
    }
    if (m_scanning) {
        m_scanner.stop();
        m_scanning = false;
        m_warnings = {i18nc("@info",
                            "The search was cancelled, so nothing is marked and hidden parts are not listed. Text you "
                            "cannot see is removed anyway.")};
        Q_EMIT scanningChanged();
    }
    if (m_cleaning) {
        m_cleaner.stop();
        m_cleaning = false;
        Q_EMIT cleaningChanged();
    }
}

QJsonObject Document::job(bool usePictures) const
{
    QJsonArray terms;
    QJsonArray found;
    QJsonArray keep;
    for (const Target &target : m_targets) {
        // The first area is enough for the engine to know the place.
        QJsonArray removed;
        QJsonArray kept;
        for (int i = 0; i < target.places.size(); ++i) {
            (target.ticked.at(i) ? removed : kept).append(target.places.at(i).first());
        }
        if (!removed.isEmpty() || target.places.isEmpty()) {
            const QJsonObject entry{{u"text"_s, target.text},
                                    {u"places"_s, kept.isEmpty() ? QJsonArray() : removed},
                                    {u"kept_characters"_s, keptCharacters(target.text, target.part)}};
            (target.typed ? terms : found).append(entry);
        }
        if (!kept.isEmpty()) {
            keep.append(QJsonObject{{u"text"_s, target.text}, {u"places"_s, removed.isEmpty() ? QJsonArray() : kept}});
        }
    }
    return {{u"terms"_s, terms},
            {u"found"_s, found},
            {u"keep"_s, keep},
            {u"areas"_s, m_boxes},
            {u"hidden_text"_s, m_removeUnseenText && (hasUnseenText() || !m_scanned)},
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
        const bool failed = m_cleaner.state() == WorkerClient::State::Failed;
        m_cleanError = failed ? m_cleaner.errorText() : Texts::error(answer.error);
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
            reviveViewer();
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

QList<int> Document::ticks() const
{
    return m_ticks;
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

QString Document::selectedText() const
{
    return m_selectedText;
}

const QJsonArray &Document::selectedAreas() const
{
    return m_selectedAreas;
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
