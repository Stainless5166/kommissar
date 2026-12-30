#pragma once

#include <QByteArray>

#include <optional>

/**
 * Splits the byte stream from a worker into messages.
 *
 * Each message is a little-endian 32-bit length followed by JSON. The Rust
 * counterpart is crates/kommissar-engine/src/protocol.rs.
 */
class FrameReader {
public:
    /** Largest accepted message. */
    static constexpr quint32 MaxMessage = 16 * 1024 * 1024;

    void append(const QByteArray &bytes);

    /** Takes the next complete message, if there is one. */
    [[nodiscard]] std::optional<QByteArray> next();

    /** True once a message was too large. No more messages will follow. */
    [[nodiscard]] bool isBroken() const;

private:
    QByteArray m_buffer;
    bool m_broken = false;
};

/** Adds the length in front of a message. */
[[nodiscard]] QByteArray frame(const QByteArray &message);
