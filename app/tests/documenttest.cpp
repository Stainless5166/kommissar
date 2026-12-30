#include "document.h"

#include "testpdf.h"

#include <QSignalSpy>
#include <QTest>

using namespace Qt::StringLiterals;

/** Takes a scan that did not come from the engine. */
class ScanReader : public Document {
public:
    using Document::readScan;
};

/** Uses the real engine, which is next to this program. */
class DocumentTest : public QObject {
    Q_OBJECT

    QTemporaryDir m_folder;

    static bool hasItem(const Document &document, const QString &section, const QString &title)
    {
        const QVariantList items = document.items();
        return std::ranges::any_of(items, [&](const QVariant &item) {
            const QVariantMap map = item.toMap();
            return map[u"section"_s] == section && map[u"title"_s].toString().contains(title);
        });
    }

    void openLetter(Document &document)
    {
        document.open(QUrl::fromLocalFile(TestPdf::write(m_folder, TestPdf::letter())));
        QTRY_COMPARE(document.state(), Document::State::Ready);
        QTRY_VERIFY(!document.isScanning());
    }

private Q_SLOTS:
    void showsWhatIsVisibleAndWhatIsNot()
    {
        Document document;
        openLetter(document);
        QCOMPARE(document.pages().size(), 1);
        QVERIFY(hasItem(document, u"Personal data"_s, u"z.quill@example.org"_s));
        QVERIFY(hasItem(document, u"Personal data"_s, u"01632 960123"_s));
        QVERIFY(hasItem(document, u"Text you cannot see"_s, u"Prudence"_s));
        QVERIFY(hasItem(document, u"Text you cannot see"_s, u"Ghostley"_s));
        QVERIFY(hasItem(document, u"Hidden in the file"_s, u"Infoworth"_s));
        QVERIFY(hasItem(document, u"Hidden in the file"_s, u"owes 40 pounds"_s));
        QCOMPARE(document.warnings().size(), 1);
        QVERIFY(document.hasUnseenText());

        const auto &marks = document.marks();
        const auto covered = std::ranges::find_if(marks, [](const Document::Mark &mark) {
            return mark.text.contains(u"Prudence"_s);
        });
        QVERIFY(covered != marks.cend());
        QCOMPARE(document.itemAt(1, covered->area.center()), covered->item);
        QCOMPARE(document.itemAt(1, QPointF(1, 1)), -1);
    }

    void cleansAndSaves()
    {
        Document document;
        openLetter(document);
        QCOMPARE(document.ticks().first(3), QList<int>(3, Qt::Checked));
        document.setTicked(0, false);
        QCOMPARE(document.ticks().constFirst(), Qt::Unchecked);
        document.addTerm(u"zebedee quill"_s);
        document.addTerm(u"zebedee quill"_s);
        QTRY_COMPARE(document.items().constFirst().toMap()[u"title"_s], u"zebedee quill"_s);
        document.addBox(1, QRectF(40, 40, 200, 40));
        document.addBox(1, QRectF(40, 40, 1, 1));
        document.addBox(2, QRectF(40, 40, 50, 50));

        document.clean();
        QVERIFY(document.isCleaning());
        QTRY_VERIFY(!document.isCleaning());
        QCOMPARE(document.cleanError(), QString());
        Document *result = document.result();
        QVERIFY(result);
        QTRY_VERIFY(!result->isScanning());
        QTRY_COMPARE(result->check(), Document::Check::Passed);
        // The one that was kept is pointed out again, and nothing else.
        QCOMPARE(result->items().size(), 1);
        QVERIFY(hasItem(*result, u"Personal data"_s, u"01632 960123"_s));
        QCOMPARE(result->marks().constFirst().kind, Document::Mark::Kind::Kept);

        const QSignalSpy notices(result, &Document::notice);
        const QSignalSpy saves(result, &Document::saved);
        result->save(QUrl::fromLocalFile(m_folder.filePath(u"letter.pdf"_s)));
        QCOMPARE(notices.size(), 1);
        QCOMPARE(saves.size(), 0);
        const QString path = m_folder.filePath(u"clean.pdf"_s);
        result->save(QUrl::fromLocalFile(path));
        QCOMPARE(saves.size(), 1);

        QFile original(m_folder.filePath(u"letter.pdf"_s));
        QVERIFY(original.open(QIODevice::ReadOnly));
        QCOMPARE(original.readAll(), TestPdf::letter());

        Document saved;
        saved.open(QUrl::fromLocalFile(path));
        QTRY_VERIFY(saved.state() == Document::State::Ready && !saved.isScanning());
        QCOMPARE(saved.items().size(), 1);
        // Only copies that were checked can be saved.
        saved.save(QUrl::fromLocalFile(m_folder.filePath(u"other.pdf"_s)));
        QVERIFY(!QFile::exists(m_folder.filePath(u"other.pdf"_s)));
    }

    void whatWasAddedCanBeTakenBack()
    {
        Document document;
        openLetter(document);
        const qsizetype before = document.items().size();
        const qsizetype marks = document.marks().size();
        document.addBox(1, QRectF(40, 40, 200, 40));
        QCOMPARE(document.items().size(), before + 1);
        // Findings cannot be deleted, only kept.
        document.removeItem(1);
        QCOMPARE(document.items().size(), before + 1);
        document.removeItem(0);
        QCOMPARE(document.items().size(), before);
        QCOMPARE(document.marks().size(), marks);
        const QSignalSpy notices(&document, &Document::notice);
        document.addTerm(u" - "_s);
        QTRY_COMPARE(notices.size(), 1);
    }

    void groupsCanBeOpenedAndDecidedInPart()
    {
        const auto area = [](int page, int top) {
            return QJsonObject{{u"page"_s, page}, {u"x0"_s, 10}, {u"y0"_s, top}, {u"x1"_s, 50}, {u"y1"_s, top + 10}};
        };
        const auto finding = [](const QString &text, const QJsonArray &areas) {
            QJsonArray places;
            for (const QJsonValue one : areas) {
                places.append(QJsonArray{one});
            }
            return QJsonObject{{u"kind"_s, u"phone"_s}, {u"text"_s, text}, {u"places"_s, places}};
        };
        const QJsonObject scan{
            {u"findings"_s,
             QJsonArray{finding(u"Ann Lee"_s, {area(1, 0), area(2, 0)}), finding(u"555"_s, {area(1, 20)}),
                        finding(u"1 High Street"_s, {area(1, 40)})}},
            {u"entities"_s,
             QJsonArray{QJsonObject{{u"name"_s, u"Ann Lee"_s}, {u"findings"_s, QJsonArray{0, 1}}},
                        QJsonObject{{u"name"_s, QJsonValue::Null},
                                    {u"shared_by"_s, QJsonArray{u"Ann Lee"_s, u"Bob Ray"_s}},
                                    {u"findings"_s, QJsonArray{2}}}}},
        };
        ScanReader document;
        document.readScan(scan);
        const auto titles = [&document] {
            QStringList titles;
            for (const QVariant &item : document.items()) {
                titles << item.toMap()[u"title"_s].toString();
            }
            return titles;
        };
        // The address is not among what belongs to Ann.
        QCOMPARE(titles(), (QStringList{u"Ann Lee"_s, u"Ann Lee"_s, u"555"_s, u"1 High Street"_s, u"1 High Street"_s}));
        QCOMPARE(document.items().at(3).toMap()[u"details"_s], u"Shared by Ann Lee, Bob Ray"_s);
        QCOMPARE(document.ticks(), QList<int>(5, Qt::Checked));

        // One place of one text, which makes everything above it partly ticked.
        document.setExpanded(1, true);
        QCOMPARE(titles().mid(1, 3), (QStringList{u"Ann Lee"_s, u"Place 1"_s, u"Place 2"_s}));
        document.setTicked(3, false);
        using enum Qt::CheckState;
        QCOMPARE(document.ticks(),
                 (QList<int>{PartiallyChecked, PartiallyChecked, Checked, Unchecked, Checked, Checked, Checked}));
        QCOMPARE(document.itemAt(2, QPointF(20, 5)), 3);

        // The whole person. The shared address does not change.
        document.setTicked(0, false);
        QCOMPARE(document.ticks(),
                 (QList<int>{Unchecked, Unchecked, Unchecked, Unchecked, Unchecked, Checked, Checked}));
        document.setExpanded(0, false);
        QCOMPARE(titles().size(), 3);
        QCOMPARE(document.itemAt(2, QPointF(20, 5)), 0);
    }

    void showsThatAKeptTextProtectsWhatIsInsideIt()
    {
        Document document;
        openLetter(document);
        document.addTerm(u"quill"_s);
        QTRY_COMPARE(document.items().constFirst().toMap()[u"title"_s], u"quill"_s);
        const auto removed = [&document] {
            return std::ranges::count_if(document.marks(), [](const Document::Mark &mark) {
                return mark.kind == Document::Mark::Kind::Removed && mark.target == 3;
            });
        };
        // Twice as a name, and in the email address.
        QCOMPARE(removed(), 3);
        document.setTicked(2, false);
        QCOMPARE(document.items().at(2).toMap()[u"title"_s], u"z.quill@example.org"_s);
        QCOMPARE(removed(), 2);

        document.clean();
        QTRY_VERIFY(!document.isCleaning());
        const Document *result = document.result();
        QVERIFY(result);
        QTRY_VERIFY(!result->isScanning());
        QTRY_COMPARE(result->check(), Document::Check::Passed);
        QVERIFY(hasItem(*result, u"Personal data"_s, u"z.quill@example.org"_s));
    }

    void removesPartsAndSinglePlaces()
    {
        Document document;
        openLetter(document);
        document.addTerm(u"Zebedee Quill"_s);
        QTRY_COMPARE(document.items().constFirst().toMap()[u"title"_s], u"Zebedee Quill"_s);
        document.setExpanded(0, true);
        document.setTicked(2, false);
        document.setPart(0, Document::Part::LastInitial);
        QVERIFY(document.items().constFirst().toMap()[u"details"_s].toString().contains(u"initial stays"_s));
        document.clean();
        QTRY_VERIFY(!document.isCleaning());
        QCOMPARE(document.cleanError(), QString());
        Document *result = document.result();
        QVERIFY(result);
        QTRY_COMPARE(result->check(), Document::Check::Passed);
        QTRY_COMPARE(result->state(), Document::State::Ready);
        // Once in full, and the initial of the other.
        QTRY_VERIFY(!result->isScanning());
        const qsizetype before = result->items().size();
        result->addTerm(u"Zebedee Quill"_s);
        QTRY_COMPARE(result->items().size(), before + 1);
        QCOMPARE(result->items().constFirst().toMap()[u"details"_s], u"Found once · page 1"_s);
        result->addTerm(u"Q"_s);
        QTRY_COMPARE(result->items().size(), before + 2);
        QCOMPARE(result->items().at(1).toMap()[u"title"_s], u"Q"_s);
        QCOMPARE(result->items().at(1).toMap()[u"details"_s], u"Found 2 times · page 1"_s);
    }

    void removesWhatWasSelected()
    {
        Document document;
        openLetter(document);
        // "Zebedee Quill" is there twice: in the greeting and where it is signed.
        document.addTerm(u"Zebedee Quill"_s);
        QTRY_COMPARE(document.items().constFirst().toMap()[u"title"_s], u"Zebedee Quill"_s);
        const auto &marks = document.marks();
        const auto mark = std::ranges::find(marks, 0, &Document::Mark::item);
        QVERIFY(mark != marks.cend());
        const QRectF name = mark->area;
        document.removeItem(0);

        const QPointF start(name.left() + 1, name.center().y());
        const QPointF end(name.right() - 1, name.center().y());
        // Only the last of many counts.
        for (const double x : {60.0, 90.0, 100.0}) {
            document.select(1, start, {x, start.y()});
        }
        document.select(1, end, start);
        QTRY_COMPARE(document.selectedText(), u"Zebedee Quill"_s);
        QCOMPARE(document.selectedAreas().size(), 1);

        document.removeSelection(false);
        QCOMPARE(document.selectedText(), QString());
        QTRY_COMPARE(document.items().constFirst().toMap()[u"title"_s], u"Zebedee Quill"_s);
        QCOMPARE(document.ticks().constFirst(), Qt::PartiallyChecked);

        document.select(1, start, end);
        QTRY_VERIFY(!document.selectedText().isEmpty());
        document.removeSelection(true);
        QTRY_COMPARE(document.ticks().constFirst(), Qt::Checked);
        QCOMPARE(document.items().at(1).toMap()[u"section"_s], u"Personal data"_s);

        // A click clears the selection, even if the engine still works on it.
        document.select(1, start, end);
        document.clearSelection();
        QTest::qWait(200);
        QCOMPARE(document.selectedText(), QString());
    }

    void canBeCancelled()
    {
        Document document;
        const QUrl url = QUrl::fromLocalFile(TestPdf::write(m_folder, TestPdf::letter()));
        document.open(url);
        QCOMPARE(document.state(), Document::State::Loading);
        document.cancel();
        QCOMPARE(document.state(), Document::State::Empty);

        openLetter(document);
        document.addTerm(u"Zebedee"_s);
        QTRY_VERIFY(hasItem(document, u"Marked by you"_s, u"Zebedee"_s));
        document.clean();
        QVERIFY(document.isCleaning());
        document.cancel();
        QVERIFY(!document.isCleaning());
        QTest::qWait(300);
        QVERIFY(!document.result());
        QCOMPARE(document.cleanError(), QString());
        // Nothing is lost, and it can be started again.
        document.clean();
        QTRY_VERIFY(document.result());
    }

    void explainsWhatItCannotOpen()
    {
        Document document;
        document.open(QUrl::fromLocalFile(TestPdf::write(m_folder, "no PDF")));
        QTRY_COMPARE(document.state(), Document::State::Failed);
        QVERIFY2(document.errorText().contains(u"not a PDF"_s), qPrintable(document.errorText()));
        document.open(QUrl::fromLocalFile(m_folder.path()));
        QCOMPARE(document.state(), Document::State::Failed);
        document.open(QUrl(u"https://example.org/a.pdf"_s));
        QCOMPARE(document.state(), Document::State::Failed);
        // It can still be used afterwards.
        openLetter(document);
    }
};

QTEST_GUILESS_MAIN(DocumentTest)
#include "documenttest.moc"
