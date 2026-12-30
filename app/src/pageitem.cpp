#include "pageitem.h"

#include <QFontMetricsF>
#include <QPainter>
#include <QQuickWindow>

namespace {

// Fixed, because the pages are always white, whatever the colour scheme.
constexpr QColor RemovedColor(20, 20, 20, 170);
constexpr QColor KeptColor(200, 110, 0);
constexpr QColor HiddenColor(150, 20, 150);
constexpr QColor HiddenPaper(250, 235, 250);
constexpr QColor SelectedColor(30, 120, 230);
constexpr QColor SelectionColor(30, 120, 230, 90);

}

PageItem::PageItem(QQuickItem *parent)
    : QQuickPaintedItem(parent)
{
    setFillColor(Qt::white);
}

void PageItem::paint(QPainter *painter)
{
    painter->setRenderHints(QPainter::SmoothPixmapTransform | QPainter::Antialiasing);
    painter->drawImage(boundingRect(), m_image);
    if (!m_document || m_page < 1 || m_page > m_document->pages().size()) {
        return;
    }
    const double points = m_document->pages().at(m_page - 1).toMap()[QStringLiteral("width")].toDouble();
    if (points <= 0) {
        return;
    }
    const double scale = width() / points;
    const auto &marks = m_document->marks();
    // Hidden text first, so that marks for removal stay visible on top.
    for (const bool hidden : {true, false}) {
        for (const Document::Mark &mark : marks) {
            if (mark.page == m_page && (mark.kind == Document::Mark::Kind::Hidden) == hidden) {
                const QRectF area(mark.area.topLeft() * scale, mark.area.size() * scale);
                paintMark(painter, mark, area);
            }
        }
    }
    for (const QJsonValue line : m_document->selectedAreas()) {
        if (line[QStringLiteral("page")].toInt() == m_page) {
            const QPointF topLeft(line[QStringLiteral("x0")].toDouble(), line[QStringLiteral("y0")].toDouble());
            const QPointF bottomRight(line[QStringLiteral("x1")].toDouble(), line[QStringLiteral("y1")].toDouble());
            painter->fillRect(QRectF(topLeft * scale, bottomRight * scale), SelectionColor);
        }
    }
}

void PageItem::paintMark(QPainter *painter, const Document::Mark &mark, const QRectF &area) const
{
    using Kind = Document::Mark::Kind;
    switch (mark.kind) {
    case Kind::Removed:
        painter->fillRect(area, RemovedColor);
        break;
    case Kind::Kept:
        painter->setPen(QPen(KeptColor, 1.5));
        painter->drawRect(area);
        break;
    case Kind::Hidden:
        if (m_showHidden && !mark.text.isEmpty()) {
            painter->fillRect(area, HiddenPaper);
            painter->setPen(HiddenColor);
            QFont font = painter->font();
            font.setPixelSize(100);
            const QSizeF size = QFontMetricsF(font).size(Qt::TextSingleLine, mark.text);
            if (!size.isEmpty() && !area.isEmpty()) {
                painter->save();
                painter->setFont(font);
                painter->translate(area.topLeft());
                painter->scale(area.width() / size.width(), area.height() / size.height());
                painter->drawText(QRectF(QPointF(), size), Qt::TextSingleLine, mark.text);
                painter->restore();
            }
        }
        painter->setPen(QPen(HiddenColor, 1.5, Qt::DashLine));
        painter->drawRect(area);
        break;
    }
    if (mark.item == m_selected) {
        painter->setPen(QPen(SelectedColor, 3));
        painter->drawRect(area.adjusted(-3, -3, 3, 3));
    }
}

void PageItem::requestImage()
{
    if (isComponentComplete() && m_document && m_page > 0 && pixelWidth() > 0) {
        m_document->draw(this);
    }
}

void PageItem::setImage(const QImage &image)
{
    m_image = image;
    const Status status = image.isNull() ? Status::Failed : Status::Shown;
    if (m_status != status) {
        m_status = status;
        Q_EMIT statusChanged();
    }
    update();
}

void PageItem::geometryChange(const QRectF &newGeometry, const QRectF &oldGeometry)
{
    QQuickPaintedItem::geometryChange(newGeometry, oldGeometry);
    if (newGeometry.width() != oldGeometry.width()) {
        requestImage();
    }
}

void PageItem::componentComplete()
{
    QQuickPaintedItem::componentComplete();
    requestImage();
}

int PageItem::pixelWidth() const
{
    const double ratio = window() == nullptr ? 1.0 : window()->effectiveDevicePixelRatio();
    return qRound(width() * ratio);
}

Document *PageItem::document() const
{
    return m_document;
}

void PageItem::setDocument(Document *document)
{
    if (m_document == document) {
        return;
    }
    if (m_document) {
        m_document->disconnect(this);
    }
    m_document = document;
    m_image = {};
    if (document != nullptr) {
        for (const auto signal : {&Document::marksChanged, &Document::selectionChanged}) {
            connect(document, signal, this, [this] {
                update();
            });
        }
    }
    Q_EMIT documentChanged();
    requestImage();
    update();
}

int PageItem::page() const
{
    return m_page;
}

void PageItem::setPage(int page)
{
    if (m_page != page) {
        m_page = page;
        m_image = {};
        Q_EMIT pageChanged();
        requestImage();
        update();
    }
}

bool PageItem::showHidden() const
{
    return m_showHidden;
}

void PageItem::setShowHidden(bool show)
{
    if (m_showHidden != show) {
        m_showHidden = show;
        Q_EMIT showHiddenChanged();
        update();
    }
}

int PageItem::selected() const
{
    return m_selected;
}

void PageItem::setSelected(int item)
{
    if (m_selected != item) {
        m_selected = item;
        Q_EMIT selectedChanged();
        update();
    }
}

PageItem::Status PageItem::status() const
{
    return m_status;
}
