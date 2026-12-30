#include "framing.h"

#include <QTest>

class FramingTest : public QObject {
    Q_OBJECT

private Q_SLOTS:
    void survivesAnySplit()
    {
        const QByteArray stream = frame("first") + frame("") + frame("third");
        for (qsizetype cut = 0; cut <= stream.size(); ++cut) {
            FrameReader reader;
            QList<QByteArray> messages;
            for (const QByteArray &part : {stream.first(cut), stream.sliced(cut)}) {
                reader.append(part);
                while (const auto message = reader.next()) {
                    messages.append(*message);
                }
            }
            QCOMPARE(messages, (QList<QByteArray>{"first", "", "third"}));
            QVERIFY(!reader.isBroken());
        }
    }

    void usesLittleEndianLengths()
    {
        QCOMPARE(frame("abc"), QByteArray::fromHex("03000000616263"));
    }

    void refusesOversizedMessages()
    {
        FrameReader reader;
        reader.append(QByteArray::fromHex("01001000"));
        QVERIFY(!reader.next());
        QVERIFY(reader.isBroken());
        reader.append(frame("ignored"));
        QVERIFY(!reader.next());
    }
};

QTEST_GUILESS_MAIN(FramingTest)
#include "framingtest.moc"
