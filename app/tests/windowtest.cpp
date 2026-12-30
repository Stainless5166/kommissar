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

private Q_SLOTS:
    void initTestCase()
    {
        QQuickStyle::setStyle(u"org.kde.desktop"_s);
    }

    void showsTheEngineReply()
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

        const QString screenshot = qEnvironmentVariable("KOMMISSAR_SCREENSHOT");
        if (!screenshot.isEmpty()) {
            QTest::qWait(500);
            QVERIFY(window->grabWindow().save(screenshot));
        }
    }
};

QTEST_MAIN(WindowTest)
#include "windowtest.moc"
