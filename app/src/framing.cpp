#include "framing.h"

#include <QtEndian>

#include <utility>

void FrameReader::append(const QByteArray &bytes)
{
    if (!m_broken) {
        m_buffer.append(bytes);
    }
}

std::optional<QByteArray> FrameReader::next()
{
    constexpr qsizetype header = sizeof(quint32);
    if (m_buffer.size() < header) {
        return std::nullopt;
    }
    const auto length = qFromLittleEndian<quint32>(m_buffer.constData());
    if (length > MaxMessage) {
        m_broken = true;
        m_buffer.clear();
        return std::nullopt;
    }
    if (std::cmp_less(m_buffer.size() - header, length)) {
        return std::nullopt;
    }
    QByteArray message = m_buffer.mid(header, length);
    m_buffer.remove(0, header + length);
    return message;
}

bool FrameReader::isBroken() const
{
    return m_broken;
}

QByteArray frame(const QByteArray &message)
{
    QByteArray result(sizeof(quint32), Qt::Uninitialized);
    qToLittleEndian(static_cast<quint32>(message.size()), result.data());
    return result + message;
}
