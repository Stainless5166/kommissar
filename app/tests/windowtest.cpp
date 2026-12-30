#include "document.h"
#include "pageitem.h"
#include "settings.h"
#include "testpdf.h"
#include "workerclient.h"

#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQuickItem>
#include <QQuickStyle>
#include <QQuickWindow>
#include <QTest>
#include <QtQml/QQmlExtensionPlugin>

#include <KLocalizedQmlContext>
#include <KLocalizedString>

Q_IMPORT_QML_PLUGIN(io_github_stainless5166_kommissarPlugin)

using namespace Qt::StringLiterals;

/** Loads the real window and checks what it shows. */
class WindowTest : public QObject {
    Q_OBJECT

    QTemporaryDir m_config;

    static bool isShown(const QQuickWindow *window, const QString &name)
    {
        const auto *item = window->findChild<QQuickItem *>(name);
        return item != nullptr && item->isVisible();
    }

    /** Finds an item made by a view, which has no QObject parent. */
    static PageItem *findPage(QQuickItem *item)
    {
        if (auto *page = qobject_cast<PageItem *>(item)) {
            return page;
        }
        const auto children = item->childItems();
        for (QQuickItem *child : children) {
            if (auto *page = findPage(child)) {
                return page;
            }
        }
        return nullptr;
    }

    static int countShown(const QQuickItem *item, const QString &name)
    {
        int count = item->objectName() == name && item->isVisible() ? 1 : 0;
        const auto children = item->childItems();
        for (const QQuickItem *child : children) {
            count += countShown(child, name);
        }
        return count;
    }

    static int countSettings()
    {
        int count = 0;
        for (const QWindow *window : QGuiApplication::topLevelWindows()) {
            if (const auto *quick = qobject_cast<const QQuickWindow *>(window)) {
                count += countShown(quick->contentItem(), u"settingsMessage"_s);
            }
        }
        return count;
    }

    /** Saves a picture if KOMMISSAR_SCREENSHOTS names a directory. */
    static void saveScreenshot(QQuickWindow *window, const QString &name)
    {
        const QString directory = qEnvironmentVariable("KOMMISSAR_SCREENSHOTS");
        if (!directory.isEmpty()) {
            QTest::qWait(500);
            QVERIFY(window->grabWindow().save(directory + u'/' + name + u".png"_s));
        }
    }

private Q_SLOTS:
    void initTestCase()
    {
        KLocalizedString::setApplicationDomain("kommissar");
        // Not the settings of whoever runs the tests.
        qputenv("XDG_CONFIG_HOME", QFile::encodeName(m_config.path()));
        QQuickStyle::setStyle(u"org.kde.desktop"_s);
    }

    void showsTheEngineState()
    {
        // The window looks for the engine next to the program, which for this
        // test is the same build/bin directory.
        QCOMPARE(QCoreApplication::applicationDirPath() + "/kommissar"_L1, QStringLiteral(ENGINE_PROGRAM));

        QStringList warnings;
        QQmlApplicationEngine engine;
        connect(&engine, &QQmlEngine::warnings, this, [&warnings](const QList<QQmlError> &errors) {
            for (const QQmlError &error : errors) {
                // Kirigami makes pages first and shows them afterwards.
                if (!error.description().contains(u"was not placed in the graphics scene"_s)) {
                    warnings.append(error.toString());
                }
            }
        });
        engine.rootContext()->setContextObject(new KLocalizedQmlContext(&engine));
        engine.loadFromModule("io.github.stainless5166.kommissar", "Main");
        QCOMPARE(engine.rootObjects().size(), 1);

        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
        QVERIFY(window);
        QTRY_VERIFY(isShown(window, u"readyMessage"_s));
        QVERIFY(!isShown(window, u"failedMessage"_s));
        QCOMPARE(warnings, QStringList());

        saveScreenshot(window, u"ready"_s);

        auto *worker = window->property("worker").value<WorkerClient *>();
        QVERIFY(worker);
        worker->start(u"/nonexistent/kommissar"_s);
        QTRY_VERIFY(isShown(window, u"failedMessage"_s));
        QVERIFY(!isShown(window, u"readyMessage"_s));
        saveScreenshot(window, u"failed"_s);

        // What the "Try Again" button does.
        worker->start();
        QTRY_VERIFY(isShown(window, u"readyMessage"_s));
        QCOMPARE(warnings, QStringList());

        // A document from opening to the clean copy.
        auto *document = window->property("document").value<Document *>();
        QVERIFY(document);
        const QTemporaryDir folder;
        document->open(QUrl::fromLocalFile(TestPdf::write(folder, TestPdf::letter())));
        QTRY_VERIFY(isShown(window, u"documentView"_s));
        QTRY_VERIFY(!document->isScanning());
        QVERIFY(!isShown(window, u"readyMessage"_s));
        const auto *page = findPage(window->contentItem());
        QVERIFY(page);
        QTRY_COMPARE(page->status(), PageItem::Status::Shown);

        // With the mouse, from the start of "Dear Zebedee Quill," to its end.
        const double scale = page->width() / 420;
        const auto at = [&](double x, double y) {
            return page->mapToScene(QPointF(x, y) * scale).toPoint();
        };
        QTest::mousePress(window, Qt::LeftButton, {}, at(51, 102));
        QTest::mouseMove(window, at(100, 102));
        QTest::mouseMove(window, at(200, 102));
        QTRY_COMPARE(document->selectedText(), u"Dear Zebedee Quill,"_s);
        QTest::mouseRelease(window, Qt::LeftButton, {}, at(200, 102));
        QTRY_VERIFY(isShown(window, u"selectionMessage"_s));
        saveScreenshot(window, u"selection"_s);
        QTest::keyClick(window, Qt::Key_Delete);
        QTRY_COMPARE(document->items().constFirst().toMap()[u"title"_s], u"Dear Zebedee Quill,"_s);
        QTRY_VERIFY(!isShown(window, u"selectionMessage"_s));
        document->removeItem(0);
        // A click selects what is there: the email address.
        const auto email = document->marks().constFirst();
        QTest::mouseClick(window, Qt::LeftButton, {}, at(email.area.center().x(), email.area.center().y()));
        const auto *view = window->findChild<QQuickItem *>(u"documentView"_s);
        QTRY_COMPARE(view->property("selected").toInt(), email.item);
        QCOMPARE(document->selectedText(), QString());

        document->addTerm(u"Zebedee Quill"_s);
        QTRY_COMPARE(document->items().constFirst().toMap()[u"details"_s].toString(), u"Found 2 times · page 1"_s);
        document->addBox(1, QRectF(70, 330, 130, 50));
        document->setTicked(3, false);
        // One for each: marked, found, not visible, and hidden in the file.
        QTRY_COMPARE(countShown(window->contentItem(), u"sectionHeader"_s), 4);
        saveScreenshot(window, u"original"_s);
        window->findChild<QQuickItem *>(u"documentView"_s)->setProperty("showHidden", true);
        saveScreenshot(window, u"hidden"_s);

        document->clean();
        QTRY_VERIFY(document->result());
        QTRY_VERIFY(!document->result()->isScanning());
        QTRY_COMPARE(document->result()->check(), Document::Check::Passed);
        QTRY_VERIFY(isShown(window, u"checkMessage"_s));
        saveScreenshot(window, u"clean"_s);
        document->discardResult();
        QTRY_VERIFY(!isShown(window, u"checkMessage"_s));

        auto *settings = window->property("settings").value<Settings *>();
        QVERIFY(settings);
        QTRY_VERIFY(!settings->ocr().isEmpty());
        QCOMPARE(settings->ocr()[u"processor"_s], u"off"_s);
        QVariantMap ocr = settings->ocr();
        ocr[u"processor"_s] = u"remote"_s;
        settings->saveOcr(ocr);
        QTRY_VERIFY(settings->ocrStatus().contains(u"encrypted"_s));
        QCOMPARE(settings->errorText(), QString());
        QVERIFY(QMetaObject::invokeMethod(window, "openSettings"));
        QTRY_COMPARE(countSettings(), 1);
        for (QWindow *other : QGuiApplication::topLevelWindows()) {
            auto *dialog = qobject_cast<QQuickWindow *>(other);
            if (dialog != nullptr && dialog != window && dialog->isVisible()) {
                saveScreenshot(dialog, u"settings"_s);
                dialog->close();
            }
        }

        document->open(QUrl::fromLocalFile(TestPdf::write(folder, "no PDF")));
        QTRY_VERIFY(isShown(window, u"documentFailedMessage"_s));
        QCOMPARE(warnings, QStringList());
    }
};

QTEST_MAIN(WindowTest)
#include "windowtest.moc"
