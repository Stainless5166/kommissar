#include "workerclient.h"

#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQuickItem>
#include <QQuickStyle>
#include <QQuickWindow>
#include <QTest>
#include <QtQml/QQmlExtensionPlugin>

#include <KLocalizedQmlContext>

Q_IMPORT_QML_PLUGIN(io_github_stainless5166_kommissarPlugin)

using namespace Qt::StringLiterals;

/** Loads the real window and checks what it shows. */
class WindowTest : public QObject {
    Q_OBJECT

    static bool isShown(const QQuickWindow *window, const QString &name)
    {
        const auto *item = window->findChild<QQuickItem *>(name);
        return item != nullptr && item->isVisible();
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
                warnings.append(error.toString());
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
    }
};

QTEST_MAIN(WindowTest)
#include "windowtest.moc"
