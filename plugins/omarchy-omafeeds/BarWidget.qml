import QtQuick
import QtQuick.Controls
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "BriefModel.js" as Model

Panel {
  id: root
  moduleName: "mtd3v.omafeeds"
  ipcTarget: "mtd3v.omafeeds"

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  // State hydrated from ~/.local/state/omafeeds/bar-status.json (overridable via --set for look checks)
  property int unreadCount: 0
  property int breakingCount: 0
  property bool hasBreaking: false
  property string updatedAtIso: ""
  property var stories: []
  property bool showUnreadBadge: true
  property bool highlightBreaking: true
  property bool showSummaries: true
  property bool _statusLoadedOnce: false
  property bool syncing: false
  property string syncError: ""

  property int selectedIndex: 0
  property bool cursorActive: false

  readonly property bool vertical: bar ? bar.vertical : false
  readonly property color dimText: Qt.darker(Commons.Color.popups.text, 1.45)
  readonly property bool effectiveBreaking: hasBreaking && highlightBreaking
  readonly property Item panelFlick: panel.loadedContent ? panel.loadedContent.panelFlick : null
  readonly property Item storyColumn: panel.loadedContent ? panel.loadedContent.storyColumn : null
  readonly property var storyRepeaterItem: panel.loadedContent ? panel.loadedContent.storyRepeater : null

  function applyRawStatus(raw) {
    var prevUpdatedAt = root.updatedAtIso
    var parsed = Model.parseStatusJson(raw)
    root.unreadCount = parsed.unreadCount
    root.breakingCount = parsed.breakingCount
    root.hasBreaking = parsed.hasBreaking
    root.updatedAtIso = parsed.updatedAt
    root.showUnreadBadge = parsed.display.showUnreadBadge
    root.highlightBreaking = parsed.display.highlightBreaking
    root.showSummaries = parsed.display.showSummaries
    root.stories = parsed.stories
    if (parsed.updatedAt !== "" && parsed.updatedAt !== prevUpdatedAt) {
      root.syncError = ""
    }
    if (root.selectedIndex >= root.stories.length) {
      root.selectedIndex = Math.max(0, root.stories.length - 1)
    }
  }

  function openArticle(rawId) {
    var articleId = Model.parseArticleId(rawId)
    if (articleId <= 0 || !root.bar) return
    root.close()
    root.bar.run("omafeeds open --article " + String(articleId))
  }

  function openOmafeeds(extraArg) {
    if (!root.bar) return
    root.close()
    if (extraArg === "briefing") {
      root.bar.run("omafeeds open --briefing")
    } else {
      root.bar.run("omafeeds open")
    }
  }

  function triggerSync() {
    if (syncProc.running) return
    root.syncing = true
    syncProc.running = true
  }

  function moveCursor(dy) {
    if (root.stories.length === 0 || dy === 0) return
    if (!root.cursorActive) {
      root.cursorActive = true
      root.selectedIndex = dy > 0 ? 0 : root.stories.length - 1
      scrollCursorIntoView()
      return
    }
    root.selectedIndex = Math.max(0, Math.min(root.stories.length - 1, root.selectedIndex + dy))
    scrollCursorIntoView()
  }

  function activateCursor() {
    if (!root.cursorActive || root.stories.length === 0) return
    var idx = Math.max(0, Math.min(root.selectedIndex, root.stories.length - 1))
    var story = root.stories[idx]
    if (story) root.openArticle(story.articleId)
  }

  function scrollCursorIntoView() {
    var repeater = root.storyRepeaterItem
    if (!panelFlick || !repeater || root.selectedIndex < 0 || root.selectedIndex >= repeater.count) return
    var item = repeater.itemAt(root.selectedIndex)
    if (!item) return
    Qt.callLater(function() {
      if (!item || !panelFlick) return
      var margin = Style.space(6)
      var point = item.mapToItem(panelFlick.contentItem, 0, 0)
      var top = point.y
      var bottom = top + item.height
      var viewTop = panelFlick.contentY
      var viewBottom = viewTop + panelFlick.height
      var maxY = Math.max(0, panelFlick.contentHeight - panelFlick.height)
      if (top < viewTop + margin) panelFlick.contentY = Math.max(0, top - margin)
      else if (bottom > viewBottom - margin) panelFlick.contentY = Math.min(maxY, bottom + margin - panelFlick.height)
    })
  }

  readonly property string formattedUpdatedTime: {
    var localeName = Commons.I18n.formatLocale
    if (!root.updatedAtIso) return strings.t("footer.notSynced")
    var dt = new Date(root.updatedAtIso)
    if (isNaN(dt.getTime())) return strings.t("footer.notSynced")
    var loc = Qt.locale(localeName)
    return strings.t("footer.updated").arg(dt.toLocaleTimeString(loc, Locale.ShortFormat))
  }

  readonly property string barBadgeLabel: {
    var glyph = "\u{F0395}"
    if (root.vertical || !root.showUnreadBadge || root.unreadCount <= 0) return glyph
    var num = root.unreadCount > 99 ? "99+" : Commons.I18n.formatNumber(root.unreadCount)
    return glyph + " " + num
  }

  readonly property string safeTooltip: {
    if (root.opened) return ""
    var raw
    if (root.effectiveBreaking && root.breakingCount > 0) {
      raw = strings.tn("tooltip.breaking", root.breakingCount)
        .arg(Commons.I18n.formatNumber(root.breakingCount))
        .arg(Commons.I18n.formatNumber(root.unreadCount))
    } else if (root.unreadCount > 0) {
      raw = strings.tn("tooltip.unread", root.unreadCount)
        .arg(Commons.I18n.formatNumber(root.unreadCount))
    } else {
      raw = strings.t("tooltip.caughtUp")
    }
    return Model.sanitizePlain(raw, 120)
  }

  onOpenedChanged: {
    if (opened) {
      cursorActive = false
      selectedIndex = 0
      if (panelFlick) panelFlick.contentY = 0
      statusFile.reload()
      Qt.callLater(function() {
        if (panel.loadedContent) panel.loadedContent.forceActiveFocus()
      })
    }
  }

  Commons.Translations {
    id: strings
    directory: Qt.resolvedUrl("i18n")
  }

  Component.onCompleted: statusFile.reload()

  Process {
    id: syncProc
    command: ["omafeeds", "sync"]
    onExited: function(exitCode) {
      root.syncing = false
      if (exitCode === 0) {
        root.syncError = ""
      } else {
        root.syncError = strings.t("footer.syncFailed")
      }
      statusFile.reload()
    }
  }

  FileView {
    id: statusFile
    path: {
      var xdg = Quickshell.env("XDG_STATE_HOME")
      var base = xdg && xdg.length > 0 ? xdg : (Quickshell.env("HOME") + "/.local/state")
      return base + "/omafeeds/bar-status.json"
    }
    watchChanges: true
    printErrors: false
    onFileChanged: reload()
    onLoaded: {
      root._statusLoadedOnce = true
      root.applyRawStatus(text())
    }
    onLoadFailed: {
      if (root._statusLoadedOnce) root.applyRawStatus("")
    }
  }

  WidgetButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: root.barBadgeLabel
    active: root.effectiveBreaking
    dimmed: false
    tooltipText: root.safeTooltip

    onPressed: function(mouseButton) {
      if (mouseButton === Qt.RightButton) {
        root.openOmafeeds("briefing")
      } else {
        root.toggle()
      }
    }
  }

  KeyboardPanel {
    id: panel
    anchorItem: button
    owner: root
    bar: root.bar
    open: root.opened
    focusTarget: panel.loadedContent
    contentWidth: panel.fittedContentWidth(Style.space(380))
    contentHeight: panel.fittedContentHeight(panel.loadedContentHeight, Style.space(560))

    content: PanelKeyCatcher {
      id: keyCatcher
      property alias panelFlick: panelFlick
      property alias storyColumn: storyColumn
      property alias storyRepeater: storyRepeater
      implicitHeight: column.implicitHeight
      anchors.fill: parent

      onMoveRequested: function(dx, dy) { root.moveCursor(dy) }
      onActivateRequested: root.activateCursor()
      onCloseRequested: root.close()
      onTabRequested: function(direction) { root.switchPanel(direction) }
      onTextKey: function(t) {
        var k = t.toLowerCase()
        if (k === "r") root.triggerSync()
        else if (k === "o") root.openOmafeeds("")
        else if (k === "b") root.openOmafeeds("briefing")
      }

      Flickable {
        id: panelFlick
        anchors.fill: parent
        contentWidth: width
        contentHeight: column.implicitHeight
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        flickableDirection: Flickable.VerticalFlick
        interactive: contentHeight > height
        ScrollBar.vertical: ScrollBar { policy: ScrollBar.AsNeeded }

        Column {
          id: column
          width: panelFlick.width
          spacing: Style.space(8)

          // Header row
          Row {
            id: headerRow
            width: parent.width
            spacing: Style.space(8)

            Column {
              width: parent.width - headerActions.implicitWidth - Style.space(8)
              spacing: Style.space(2)
              anchors.verticalCenter: parent.verticalCenter

              Row {
                spacing: Style.space(6)

                PlainText {
                  text: "\u{F0395}"
                  color: root.effectiveBreaking ? Commons.Color.urgent : Commons.Color.accent
                  font.pixelSize: Style.font.subtitle
                  anchors.verticalCenter: parent.verticalCenter
                }

                PlainText {
                  text: strings.t("title")
                  color: Commons.Color.popups.text
                  font.pixelSize: Style.font.subtitle
                  font.bold: true
                  anchors.verticalCenter: parent.verticalCenter
                }
              }

              PlainText {
                width: parent.width
                elide: Text.ElideRight
                font.pixelSize: Style.font.caption
                color: root.effectiveBreaking ? Commons.Color.urgent : root.dimText
                text: {
                  if (root.effectiveBreaking && root.breakingCount > 0) {
                    return strings.tn("header.breakingAndUnread", root.breakingCount)
                      .arg(Commons.I18n.formatNumber(root.breakingCount))
                      .arg(Commons.I18n.formatNumber(root.unreadCount))
                  }
                  if (root.unreadCount > 0) {
                    return strings.tn("header.unread", root.unreadCount)
                      .arg(Commons.I18n.formatNumber(root.unreadCount))
                  }
                  return strings.t("header.caughtUp")
                }
              }
            }

            Row {
              id: headerActions
              spacing: Style.space(4)
              anchors.verticalCenter: parent.verticalCenter

              Button {
                iconText: root.syncing ? "\u{F0453}" : "\u{F0450}"
                tooltipText: root.syncing ? strings.t("action.syncing") : strings.t("action.sync")
                foreground: root.syncing ? Commons.Color.accent : Commons.Color.popups.text
                horizontalPadding: Style.space(8)
                verticalPadding: Style.space(5)
                onClicked: root.triggerSync()
              }

              Button {
                text: strings.t("action.open")
                foreground: Commons.Color.popups.text
                horizontalPadding: Style.space(10)
                verticalPadding: Style.space(5)
                onClicked: root.openOmafeeds("")
              }
            }
          }

          PanelSeparator {
            width: parent.width
            foreground: Commons.Color.popups.text
          }

          // Empty state
          Column {
            width: parent.width
            spacing: Style.space(4)
            visible: root.stories.length === 0
            topPadding: Style.space(10)
            bottomPadding: Style.space(10)

            PlainText {
              width: parent.width
              horizontalAlignment: Text.AlignHCenter
              text: strings.t("empty.title")
              color: Commons.Color.popups.text
              font.pixelSize: Style.font.body
              font.bold: true
            }

            PlainText {
              width: parent.width
              horizontalAlignment: Text.AlignHCenter
              wrapMode: Text.Wrap
              text: strings.t("empty.subtitle")
              color: root.dimText
              font.pixelSize: Style.font.caption
            }
          }

          // Top briefing story cards
          Column {
            id: storyColumn
            width: parent.width
            spacing: Style.space(6)
            visible: root.stories.length > 0

            Repeater {
              id: storyRepeater
              model: root.stories

              BorderSurface {
                id: storyCard
                required property var modelData
                required property int index
                readonly property bool highlighted: cardArea.containsMouse || (root.cursorActive && root.selectedIndex === index)
                width: parent.width
                implicitHeight: cardCol.implicitHeight + Style.space(16)
                height: implicitHeight
                radius: Style.spacing.labelGap
                color: highlighted
                  ? Style.hoverFillFor(Commons.Color.popups.text, Commons.Color.accent)
                  : Style.normalFillFor(Commons.Color.popups.text, Commons.Color.accent)
                borderSpec: Border.controlSpec(
                  highlighted ? "hover" : "normal",
                  Commons.Color.popups.text,
                  Commons.Color.accent
                )

                Behavior on color {
                  ColorAnimation {
                    duration: Style.duration(140)
                    easing.type: Easing.OutCubic
                  }
                }

                Column {
                  id: cardCol
                  anchors.left: parent.left
                  anchors.right: parent.right
                  anchors.verticalCenter: parent.verticalCenter
                  anchors.margins: Style.space(9)
                  spacing: Style.space(3)

                  // Metadata row: status dot, source, time, merged count pill
                  Item {
                    width: parent.width
                    height: Math.max(metaLeft.implicitHeight, mergedBadge.implicitHeight)

                    Row {
                      id: metaLeft
                      spacing: Style.space(5)
                      anchors.left: parent.left
                      anchors.right: mergedBadge.visible ? mergedBadge.left : parent.right
                      anchors.rightMargin: mergedBadge.visible ? Style.space(6) : 0
                      anchors.verticalCenter: parent.verticalCenter

                      Rectangle {
                        width: Style.space(6)
                        height: Style.space(6)
                        radius: width / 2
                        visible: storyCard.modelData.isUnread
                        color: (storyCard.modelData.isBreaking && root.highlightBreaking)
                          ? Commons.Color.urgent
                          : Commons.Color.accent
                        anchors.verticalCenter: parent.verticalCenter
                      }

                      PlainText {
                        text: storyCard.modelData.sourceName
                        color: Commons.Color.accent
                        font.pixelSize: Style.font.caption
                        font.bold: true
                        elide: Text.ElideRight
                        width: Math.min(implicitWidth, parent.width * 0.65)
                        anchors.verticalCenter: parent.verticalCenter
                      }

                      PlainText {
                        visible: storyCard.modelData.publishedLabel !== ""
                        text: "\u00b7"
                        color: root.dimText
                        font.pixelSize: Style.font.caption
                        anchors.verticalCenter: parent.verticalCenter
                      }

                      PlainText {
                        visible: storyCard.modelData.publishedLabel !== ""
                        text: storyCard.modelData.publishedLabel
                        color: root.dimText
                        font.pixelSize: Style.font.caption
                        elide: Text.ElideRight
                        width: Math.min(implicitWidth, Math.max(Style.space(48), parent.width * 0.35))
                        anchors.verticalCenter: parent.verticalCenter
                      }
                    }

                    Rectangle {
                      id: mergedBadge
                      visible: storyCard.modelData.extraSources > 0
                      anchors.right: parent.right
                      anchors.verticalCenter: parent.verticalCenter
                      radius: Style.space(4)
                      color: Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.16)
                      implicitWidth: mergedText.implicitWidth + Style.space(10)
                      implicitHeight: mergedText.implicitHeight + Style.space(4)

                      PlainText {
                        id: mergedText
                        anchors.centerIn: parent
                        text: strings.tn("story.merged", storyCard.modelData.extraSources)
                          .arg(Commons.I18n.formatNumber(storyCard.modelData.extraSources))
                        color: Commons.Color.accent
                        font.pixelSize: Style.font.caption
                        font.bold: true
                      }
                    }
                  }

                  // Headline
                  PlainText {
                    width: parent.width
                    text: storyCard.modelData.headline
                    color: Commons.Color.popups.text
                    font.pixelSize: Style.font.bodySmall
                    font.bold: true
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                  }

                  // Compact summary
                  PlainText {
                    width: parent.width
                    visible: root.showSummaries && storyCard.modelData.summary !== ""
                    text: storyCard.modelData.summary
                    color: root.dimText
                    font.pixelSize: Style.font.caption
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                  }
                }

                MouseArea {
                  id: cardArea
                  anchors.fill: parent
                  hoverEnabled: true
                  cursorShape: Qt.PointingHandCursor
                  onEntered: {
                    root.cursorActive = true
                    root.selectedIndex = storyCard.index
                  }
                  onClicked: root.openArticle(storyCard.modelData.articleId)
                }
              }
            }
          }

          PanelSeparator {
            width: parent.width
            foreground: Commons.Color.popups.text
          }

          // Footer row
          Item {
            width: parent.width
            height: Math.max(footerTime.implicitHeight, fullBriefBtn.implicitHeight)

            PlainText {
              id: footerTime
              anchors.left: parent.left
              anchors.right: fullBriefBtn.left
              anchors.rightMargin: Style.space(8)
              anchors.verticalCenter: parent.verticalCenter
              elide: Text.ElideRight
              text: root.syncError.length > 0 ? root.syncError : root.formattedUpdatedTime
              color: root.syncError.length > 0 ? Commons.Color.urgent : root.dimText
              font.pixelSize: Style.font.caption
            }

            Button {
              id: fullBriefBtn
              anchors.right: parent.right
              anchors.verticalCenter: parent.verticalCenter
              text: strings.t("action.fullBrief")
              foreground: Commons.Color.popups.text
              horizontalPadding: Style.space(10)
              verticalPadding: Style.space(4)
              onClicked: root.openOmafeeds("briefing")
            }
          }
        }
      }
    }
  }
}
