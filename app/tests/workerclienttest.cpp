#include "workerclient.h"

#include <QFile>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTest>

using namespace Qt::StringLiterals;
using State = WorkerClient::State;

class WorkerClientTest : public QObject {
    Q_OBJECT

    QTemporaryDir m_dir;

    /** Writes a shell script that stands in for the engine. */
    QString fakeEngine(const QByteArray &script)
    {
        QFile file(m_dir.filePath(
            QString::fromLatin1(QTest::currentDataTag() != nullptr ? QTest::currentDataTag() : "engine")));
        if (!file.open(QIODevice::WriteOnly)) {
            return {};
        }
        file.write("#!/bin/sh\n" + script);
        file.setPermissions(QFile::ReadOwner | QFile::WriteOwner | QFile::ExeOwner);
        return file.fileName();
    }

    /** A script that prints one of the shared example messages. */
    static QByteArray printExample(const char *name)
    {
        QFile file(QStringLiteral(PROTOCOL_EXAMPLES "/") + QString::fromLatin1(name));
        if (!file.open(QIODevice::ReadOnly)) {
            return "exit 99";
        }
        QByteArray octal;
        const QByteArray message = frame(file.readAll());
        for (const char byte : message) {
            octal += '\\' + QByteArray::number(static_cast<uchar>(byte), 8).rightJustified(3, '0');
        }
        return "printf '" + octal + "'\nexec /bin/sleep 60\n";
    }

private Q_SLOTS:
    void startsTheRealEngine()
    {
        WorkerClient client;
        client.start(QStringLiteral(ENGINE_PROGRAM));
        QCOMPARE(client.state(), State::Starting);
        QTRY_COMPARE(client.state(), State::Ready);
        QCOMPARE(client.sandbox(), (QStringList{u"landlock"_s, u"seccomp"_s}));
        QVERIFY(!client.version().isEmpty());

        client.start(QStringLiteral(ENGINE_PROGRAM));
        QTRY_COMPARE(client.state(), State::Ready);
        QCOMPARE(client.sandbox().size(), 2);
    }

    void reactsToEngines_data()
    {
        QTest::addColumn<QByteArray>("script");
        QTest::addColumn<State>("state");
        QTest::addColumn<QString>("error");

        QTest::newRow("example answer") << printExample("hello-response.json") << State::Ready << QString();
        QTest::newRow("wrong version") << printExample("error-response.json") << State::Failed
                                       << u"different versions"_s;
        QTest::newRow("crash") << QByteArray("kill -9 $$") << State::Failed << u"stopped unexpectedly"_s;
        QTest::newRow("silence") << QByteArray("exec /bin/sleep 60") << State::Failed << u"in time"_s;
        QTest::newRow("oversized") << QByteArray(R"(printf '\377\377\377\377'; exec /bin/sleep 60)") << State::Failed
                                   << u"understood"_s;
        QTest::newRow("not JSON") << QByteArray(R"(printf '\002\000\000\000hi'; exec /bin/sleep 60)") << State::Failed
                                  << u"understood"_s;
        QTest::newRow("clean environment")
            << QByteArray("[ -z \"$HOME$USER$KOMMISSAR_TEST\" ] && kill -9 $$; exec /bin/sleep 60") << State::Failed
            << u"stopped unexpectedly"_s;
    }

    void reactsToEngines()
    {
        QFETCH(const QByteArray, script);
        QFETCH(const State, state);
        QFETCH(const QString, error);

        qputenv("KOMMISSAR_TEST", "set");
        WorkerClient client;
        client.setTimeout(1000);
        const QSignalSpy spy(&client, &WorkerClient::stateChanged);
        client.start(fakeEngine(script));
        QTRY_COMPARE(client.state(), state);
        QVERIFY2(client.errorText().contains(error), qPrintable(client.errorText()));
        QTest::qWait(50);
        QCOMPARE(spy.count(), 2);
    }

    void doesNotWaitForeverForAnAnswer()
    {
        WorkerClient client;
        client.setAnswerLimit(300);
        client.start(fakeEngine(printExample("hello-response.json")));
        QTRY_COMPARE(client.state(), State::Ready);
        // There is no hurry while nothing is asked for.
        QTest::qWait(500);
        QCOMPARE(client.state(), State::Ready);
        int answers = 0;
        for (int i = 0; i < 2; ++i) {
            client.request(u"open"_s, {}, [&answers](const WorkerClient::Answer &answer) {
                answers += answer.result.isUndefined() ? 1 : 0;
            });
        }
        QTRY_COMPARE(client.state(), State::Failed);
        QCOMPARE(answers, 2);
        QVERIFY(client.errorText().contains("too long"_L1));
    }

    void reportsAMissingEngine()
    {
        WorkerClient client;
        client.start(u"/nonexistent/kommissar"_s);
        QTRY_COMPARE(client.state(), State::Failed);
        QVERIFY(client.errorText().contains("missing"_L1));
    }
};

QTEST_GUILESS_MAIN(WorkerClientTest)
#include "workerclienttest.moc"
