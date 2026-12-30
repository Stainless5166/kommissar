#include "document.h"

#include "testpdf.h"

#include <QSignalSpy>
#include <QTest>

using namespace Qt::StringLiterals;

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
        QCOMPARE(document.accepted(), QList<bool>(3, true));
        document.setAccepted(0, false);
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
