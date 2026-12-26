package com.qingtoolbox.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Bolt
import androidx.compose.material.icons.outlined.Shield
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.Icon
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp

/**
 * How far a disabled control fades.
 *
 * Material's own value for this is internal, so it is restated here. It has to match, or a
 * disabled hand-painted button would not dim the same amount as the Material controls around
 * it — which is exactly the kind of small inconsistency this file exists to avoid.
 */
private const val QingDisabledAlpha = 0.38f

private fun qingShape(radius: androidx.compose.ui.unit.Dp): Shape =
    RoundedCornerShape(radius)

@Composable
fun QingCard(
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    val style = LocalQingAppearance.current
    val shape = qingShape(style.cardCornerRadius)
    Card(
        modifier = modifier,
        shape = shape,
        border = BorderStroke(style.borderWidth, style.cardBorderColor),
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
        ),
        elevation = CardDefaults.cardElevation(defaultElevation = style.cardElevation),
        content = content,
    )
}

@Composable
fun QingClickableCard(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    selected: Boolean = false,
    content: @Composable ColumnScope.() -> Unit,
) {
    val style = LocalQingAppearance.current
    val shape = qingShape(style.cardCornerRadius)
    Card(
        onClick = onClick,
        modifier = modifier,
        enabled = enabled,
        shape = shape,
        border = BorderStroke(
            width = when {
                selected && enabled -> (style.borderWidth * 1.5f).coerceAtLeast(1.dp)
                else -> style.borderWidth
            },
            color = when {
                selected && enabled -> MaterialTheme.colorScheme.primary
                enabled -> style.cardBorderColor
                else -> MaterialTheme.colorScheme.outlineVariant
            },
        ),
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
            disabledContainerColor = MaterialTheme.colorScheme.surfaceContainerLow.copy(alpha = 0.60f),
        ),
        elevation = CardDefaults.cardElevation(defaultElevation = style.cardElevation),
        content = content,
    )
}

@Composable
fun QingIconSurface(
    modifier: Modifier = Modifier.size(48.dp),
    containerColor: Color = MaterialTheme.colorScheme.primaryContainer,
    usePrimaryBrush: Boolean = false,
    /**
     * Overrides the themed control radius. A tile nested inside a card can end up rounder
     * than the card itself, which makes the two read as different shapes; callers that sit
     * inside a container pass the container's radius to keep them in one family.
     */
    cornerRadius: androidx.compose.ui.unit.Dp? = null,
    content: @Composable BoxScope.() -> Unit,
) {
    val style = LocalQingAppearance.current
    val shape = qingShape(cornerRadius ?: style.controlCornerRadius)
    val brush = if (usePrimaryBrush) style.primaryBrush() else null
    val backgroundModifier = if (brush != null) {
        Modifier.background(brush, shape)
    } else {
        Modifier.background(containerColor, shape)
    }
    Box(
        modifier = modifier
            .shadow(style.controlElevation, shape)
            .clip(shape)
            .then(backgroundModifier)
            .border(style.borderWidth, style.controlBorderColor, shape),
        contentAlignment = Alignment.Center,
        content = content,
    )
}

@Composable
fun QingHeroCard(
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    val style = LocalQingAppearance.current
    val shape = qingShape(style.cardCornerRadius)
    val brush = style.primaryBrush()
    val backgroundModifier = if (brush != null) {
        Modifier.background(brush, shape)
    } else {
        Modifier.background(MaterialTheme.colorScheme.primaryContainer, shape)
    }
    val borderColor = if (style.glowStrength > 0f) {
        style.glowColor.copy(alpha = style.glowStrength * 0.30f)
    } else {
        style.cardBorderColor
    }
    Column(
        modifier = modifier
            .shadow(style.cardElevation, shape)
            .clip(shape)
            .then(backgroundModifier)
            .border(style.borderWidth, borderColor, shape)
            .padding(20.dp),
        content = content,
    )
}

@Composable
fun QingPrimaryButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    content: @Composable RowScope.() -> Unit,
) {
    val style = LocalQingAppearance.current
    val shape = qingShape(style.controlCornerRadius)
    val brush = style.primaryBrush()
    if (brush == null) {
        Button(
            onClick = onClick,
            modifier = modifier.defaultMinSize(minHeight = 48.dp),
            enabled = enabled,
            shape = shape,
            border = BorderStroke(style.borderWidth, style.controlBorderColor),
            elevation = ButtonDefaults.buttonElevation(
                defaultElevation = style.controlElevation,
                pressedElevation = style.controlElevation + style.pressedEmphasis.dp,
            ),
        ) {
            // Same spacing as the gradient path below, so an icon beside a label sits the
            // same distance from it whichever appearance is active.
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                content = content,
            )
        }
        return
    }
    // Painted by hand rather than handed to `Button` as a container colour, for two reasons.
    //
    // Material's `Button` is a `Surface`, and a `Surface` draws its own fill over the whole
    // of its shape. Painting the gradient with a `Modifier.background` underneath it therefore
    // did not paint the button: the gradient showed only in the ring between the modifier's
    // outline and the inset the Surface's content happened to occupy, so the label sat on a
    // paler inner rectangle with a visible seam around it. The preview swatch never had the
    // fault because it is a plain `Box` with no Surface of its own to collide with.
    //
    // `ButtonDefaults` also tints its container per elevation state, which would fight a
    // gradient it cannot represent. Driving the whole control from a `Box` removes both
    // problems instead of stacking workarounds on top of them.
    Box(
        modifier = modifier
            .defaultMinSize(minHeight = 48.dp)
            .clip(shape)
            .background(brush)
            .border(style.borderWidth, style.controlBorderColor, shape)
            .clickable(
                enabled = enabled,
                role = Role.Button,
                onClick = onClick,
            )
            .padding(horizontal = 24.dp, vertical = 8.dp)
            .alpha(if (enabled) 1f else QingDisabledAlpha),
        contentAlignment = Alignment.Center,
    ) {
        // `Button` normally publishes its content colour for the label to inherit; painting
        // the control by hand means supplying that here, or the text would keep whatever
        // colour the surrounding card set.
        CompositionLocalProvider(LocalContentColor provides style.gradientContentColor) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                content = content,
            )
        }
    }
}

@Composable
fun QingSecondaryButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    content: @Composable RowScope.() -> Unit,
) {
    val style = LocalQingAppearance.current
    val shape = qingShape(style.controlCornerRadius)
    OutlinedButton(
        onClick = onClick,
        modifier = modifier.defaultMinSize(minHeight = 48.dp),
        enabled = enabled,
        shape = shape,
        border = BorderStroke(style.borderWidth, style.controlBorderColor),
        colors = ButtonDefaults.outlinedButtonColors(),
        content = content,
    )
}

@Composable
fun QingListItem(
    modifier: Modifier = Modifier,
    leadingContent: @Composable (() -> Unit)? = null,
    headlineContent: @Composable () -> Unit,
    supportingContent: (@Composable (() -> Unit))? = null,
    trailingContent: (@Composable (() -> Unit))? = null,
) {
    val style = LocalQingAppearance.current
    val shape = qingShape(style.cardCornerRadius)
    ListItem(
        modifier = modifier
            .clip(shape)
            .border(style.borderWidth, style.cardBorderColor, shape),
        leadingContent = leadingContent,
        headlineContent = headlineContent,
        supportingContent = supportingContent,
        trailingContent = trailingContent,
        colors = ListItemDefaults.colors(
            containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
        ),
    )
}

@Composable
fun QingSwitch(
    checked: Boolean,
    onCheckedChange: ((Boolean) -> Unit)?,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    val style = LocalQingAppearance.current
    val scheme = MaterialTheme.colorScheme
    val checkedBorder = style.controlBorderColor.copy(
        alpha = (0.55f + style.focusEmphasis).coerceAtMost(1f),
    )
    val uncheckedBorder = style.controlBorderColor.copy(
        alpha = (0.40f + style.hoverEmphasis).coerceAtMost(1f),
    )
    val colors = when (style.navigationStyle) {
        QingNavigationStyle.CIRCUIT -> SwitchDefaults.colors(
            checkedThumbColor = scheme.onPrimary,
            checkedTrackColor = scheme.primary,
            checkedBorderColor = checkedBorder,
            uncheckedThumbColor = scheme.primaryContainer,
            uncheckedTrackColor = scheme.surface,
            uncheckedBorderColor = uncheckedBorder,
        )
        QingNavigationStyle.TERMINAL -> SwitchDefaults.colors(
            checkedThumbColor = scheme.onPrimary,
            checkedTrackColor = scheme.primary,
            checkedBorderColor = checkedBorder,
            uncheckedThumbColor = scheme.surfaceContainerHigh,
            uncheckedTrackColor = scheme.surface,
            uncheckedBorderColor = uncheckedBorder,
        )
        QingNavigationStyle.SOFT -> SwitchDefaults.colors(
            checkedThumbColor = scheme.onPrimary,
            checkedTrackColor = scheme.primary,
            checkedBorderColor = checkedBorder,
            uncheckedThumbColor = scheme.onSurfaceVariant,
            uncheckedTrackColor = scheme.surfaceContainerHigh,
            uncheckedBorderColor = uncheckedBorder,
        )
        QingNavigationStyle.NOVA -> SwitchDefaults.colors(
            checkedThumbColor = scheme.onPrimary,
            checkedTrackColor = scheme.primary,
            checkedBorderColor = checkedBorder,
            uncheckedThumbColor = scheme.primaryContainer,
            uncheckedTrackColor = scheme.surface,
            uncheckedBorderColor = uncheckedBorder,
        )
        // Metal keeps the track recessive and lets the border carry the machined edge; the
        // unchecked thumb is the bright part, like a polished slider in a dark channel.
        QingNavigationStyle.METAL -> SwitchDefaults.colors(
            checkedThumbColor = scheme.onPrimary,
            checkedTrackColor = scheme.primary,
            checkedBorderColor = checkedBorder,
            uncheckedThumbColor = scheme.onPrimary,
            uncheckedTrackColor = scheme.surfaceContainerHigh,
            uncheckedBorderColor = uncheckedBorder,
        )
        QingNavigationStyle.AURORA -> SwitchDefaults.colors(
            checkedThumbColor = scheme.onPrimary,
            checkedTrackColor = scheme.primary,
            checkedBorderColor = checkedBorder,
            uncheckedThumbColor = scheme.primaryContainer,
            uncheckedTrackColor = scheme.surfaceContainer,
            uncheckedBorderColor = uncheckedBorder,
        )
        QingNavigationStyle.STANDARD -> SwitchDefaults.colors(
            checkedThumbColor = scheme.onPrimary,
            checkedTrackColor = scheme.primary,
            checkedBorderColor = checkedBorder,
            uncheckedThumbColor = scheme.outline,
            uncheckedTrackColor = scheme.surfaceContainerLow,
            uncheckedBorderColor = uncheckedBorder,
        )
    }
    Switch(
        checked = checked,
        onCheckedChange = onCheckedChange,
        modifier = modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp),
        enabled = enabled,
        colors = colors,
    )
}

@Composable
fun QingCheckbox(
    checked: Boolean,
    onCheckedChange: ((Boolean) -> Unit)?,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    val style = LocalQingAppearance.current
    val scheme = MaterialTheme.colorScheme
    Checkbox(
        checked = checked,
        onCheckedChange = onCheckedChange,
        modifier = modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp),
        enabled = enabled,
        colors = CheckboxDefaults.colors(
            checkedColor = scheme.primary,
            checkmarkColor = scheme.onPrimary,
            uncheckedColor = style.controlBorderColor,
            disabledCheckedColor = scheme.primary.copy(alpha = 0.38f),
            disabledUncheckedColor = scheme.outline.copy(alpha = 0.38f),
        ),
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun QingTopAppBar(
    title: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    navigationIcon: (@Composable () -> Unit)? = null,
    actions: (@Composable RowScope.() -> Unit)? = null,
) {
    val style = LocalQingAppearance.current
    // The top bar is a flat edge-to-edge surface: no rounding, and the hairline
    // below it is a straight line rather than an arc.
    val shape = RectangleShape
    val containerColor = when (style.navigationStyle) {
        QingNavigationStyle.CIRCUIT -> MaterialTheme.colorScheme.surface.copy(alpha = 0.96f)
        QingNavigationStyle.TERMINAL -> MaterialTheme.colorScheme.surface
        QingNavigationStyle.SOFT -> MaterialTheme.colorScheme.surfaceContainer.copy(alpha = 0.94f)
        QingNavigationStyle.NOVA -> MaterialTheme.colorScheme.surface.copy(alpha = 0.96f)
        QingNavigationStyle.METAL -> MaterialTheme.colorScheme.surfaceContainerHigh
        QingNavigationStyle.AURORA -> MaterialTheme.colorScheme.surface.copy(alpha = 0.94f)
        QingNavigationStyle.STANDARD -> MaterialTheme.colorScheme.background
    }
    TopAppBar(
        modifier = modifier
            .clip(shape)
            .border(style.borderWidth, style.cardBorderColor, shape),
        title = title,
        navigationIcon = navigationIcon ?: {},
        actions = actions ?: {},
        colors = TopAppBarDefaults.topAppBarColors(
            containerColor = containerColor,
            scrolledContainerColor = containerColor,
        ),
    )
}

@Composable
fun QingDivider(modifier: Modifier = Modifier) {
    val style = LocalQingAppearance.current
    HorizontalDivider(
        modifier = modifier,
        thickness = style.borderWidth,
        color = style.cardBorderColor,
    )
}

@Composable
fun QingNavigationBar(
    modifier: Modifier = Modifier,
    content: @Composable RowScope.() -> Unit,
) {
    val style = LocalQingAppearance.current
    // Matches the top bar: a flat edge-to-edge surface with a straight hairline.
    val shape = RectangleShape
    val containerColor = when (style.navigationStyle) {
        QingNavigationStyle.CIRCUIT -> MaterialTheme.colorScheme.surface.copy(alpha = 0.96f)
        QingNavigationStyle.TERMINAL -> MaterialTheme.colorScheme.surface
        QingNavigationStyle.SOFT -> MaterialTheme.colorScheme.surfaceContainer
        QingNavigationStyle.NOVA -> MaterialTheme.colorScheme.surface.copy(alpha = 0.98f)
        QingNavigationStyle.METAL -> MaterialTheme.colorScheme.surfaceContainerHigh
        QingNavigationStyle.AURORA -> MaterialTheme.colorScheme.surface.copy(alpha = 0.96f)
        QingNavigationStyle.STANDARD -> MaterialTheme.colorScheme.surface
    }
    NavigationBar(
        modifier = modifier
            .clip(shape)
            .border(style.borderWidth, style.cardBorderColor, shape),
        containerColor = containerColor,
        tonalElevation = style.cardElevation,
        content = content,
    )
}

@Composable
fun RowScope.QingNavigationBarItem(
    selected: Boolean,
    onClick: () -> Unit,
    icon: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    label: (@Composable () -> Unit)? = null,
) {
    val style = LocalQingAppearance.current
    val primary = MaterialTheme.colorScheme.primary
    val itemColors = when (style.navigationStyle) {
        QingNavigationStyle.CIRCUIT -> NavigationBarItemDefaults.colors(
            selectedIconColor = primary,
            selectedTextColor = primary,
            indicatorColor = primary.copy(alpha = 0.18f),
        )
        QingNavigationStyle.TERMINAL -> NavigationBarItemDefaults.colors(
            selectedIconColor = primary,
            selectedTextColor = primary,
            indicatorColor = primary.copy(alpha = 0.12f),
        )
        QingNavigationStyle.SOFT -> NavigationBarItemDefaults.colors(
            selectedIconColor = MaterialTheme.colorScheme.onPrimaryContainer,
            selectedTextColor = MaterialTheme.colorScheme.onSurface,
            indicatorColor = MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.78f),
        )
        QingNavigationStyle.NOVA -> NavigationBarItemDefaults.colors(
            selectedIconColor = primary,
            selectedTextColor = primary,
            indicatorColor = primary.copy(alpha = 0.17f),
        )
        // Metal uses the container colour as the indicator so the selected tab reads as a
        // recessed panel pressed into the bar, not a coloured highlight on top of it.
        QingNavigationStyle.METAL -> NavigationBarItemDefaults.colors(
            selectedIconColor = MaterialTheme.colorScheme.onSurface,
            selectedTextColor = MaterialTheme.colorScheme.onSurface,
            indicatorColor = MaterialTheme.colorScheme.surfaceContainerLowest,
        )
        QingNavigationStyle.AURORA -> NavigationBarItemDefaults.colors(
            selectedIconColor = primary,
            selectedTextColor = primary,
            indicatorColor = primary.copy(alpha = 0.20f),
        )
        QingNavigationStyle.STANDARD -> NavigationBarItemDefaults.colors()
    }
    NavigationBarItem(
        selected = selected,
        onClick = onClick,
        icon = icon,
        modifier = modifier,
        enabled = enabled,
        label = label,
        colors = itemColors,
    )
}

@Composable
fun QingEmptyState(
    icon: @Composable () -> Unit,
    title: String,
    body: String,
    modifier: Modifier = Modifier,
) {
    Box(modifier = modifier, contentAlignment = Alignment.Center) {
        QingCard(
            modifier = Modifier
                .fillMaxWidth()
                .padding(24.dp),
        ) {
            Column(
                modifier = Modifier.padding(28.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                QingIconSurface(
                    modifier = Modifier.size(56.dp),
                    containerColor = MaterialTheme.colorScheme.primaryContainer,
                ) {
                    icon()
                }
                Text(
                    title,
                    style = MaterialTheme.typography.titleLarge,
                    textAlign = TextAlign.Center,
                )
                Text(
                    body,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
            }
        }
    }
}

@Composable
fun QingThemePreview(
    theme: AppearanceTheme,
    modifier: Modifier = Modifier,
) {
    QingToolboxTheme(appearance = theme) {
        val style = LocalQingAppearance.current
        val shape = qingShape(style.controlCornerRadius)
        val primaryBrush = style.primaryBrush()
        Row(
            modifier = modifier
                .fillMaxWidth()
                .clip(qingShape(style.cardCornerRadius))
                .background(MaterialTheme.colorScheme.surface)
                .border(style.borderWidth, style.cardBorderColor, qingShape(style.cardCornerRadius))
                .padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            PreviewSwatch(
                label = stringResource(R.string.preview_primary),
                shape = shape,
                brush = primaryBrush,
                color = MaterialTheme.colorScheme.primary,
                // This swatch is what showed the defect most plainly: it paints the gradient
                // and inked it with `onPrimary`, so in a dark scheme the label on a bright
                // aurora sweep came out grey.
                contentColor = style.contentColorOnAccent(),
                modifier = Modifier.weight(1f),
            )
            PreviewSwatch(
                label = stringResource(R.string.preview_secondary),
                shape = shape,
                brush = null,
                color = MaterialTheme.colorScheme.secondaryContainer,
                contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
                modifier = Modifier.weight(1f),
                borderColor = style.controlBorderColor,
            )
            QingSwitch(
                checked = true,
                onCheckedChange = {},
                enabled = true,
            )
        }
    }
}

@Composable
private fun PreviewSwatch(
    label: String,
    shape: Shape,
    brush: Brush?,
    color: Color,
    contentColor: Color,
    modifier: Modifier = Modifier,
    borderColor: Color = Color.Transparent,
) {
    val backgroundModifier = if (brush != null) {
        Modifier.background(brush, shape)
    } else {
        Modifier.background(color, shape)
    }
    Box(
        modifier = modifier
            .defaultMinSize(minHeight = 40.dp)
            .clip(shape)
            .then(backgroundModifier)
            .border(1.dp, borderColor, shape),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = contentColor, style = MaterialTheme.typography.labelMedium)
    }
}

@Composable
fun QingStatusText(
    text: String,
    modifier: Modifier = Modifier,
) {
    val style = LocalQingAppearance.current
    Text(
        text = text,
        modifier = modifier,
        style = MaterialTheme.typography.bodySmall,
        fontFamily = if (style.technicalMonospaceEnabled) FontFamily.Monospace else null,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

private val QingStatusDotSize = 8.dp

/**
 * Reachability dot that sits to the left of an online/offline label.
 *
 * The two colours are stated outright instead of being taken from the scheme. A status
 * colour has to keep its meaning: `primary` is green in one appearance and violet in
 * another, so tinting "online" with it would read as reachable in one theme and as nothing
 * in particular in the next. This pair also lands at roughly 4:1 against both the light and
 * the dark surfaces the appearances use, so a single pair serves all of them.
 *
 * Deliberately decorative — the label beside it already carries the state, so the dot adds
 * no semantics and is not announced twice by a screen reader.
 */
@Composable
fun QingStatusDot(
    online: Boolean,
    modifier: Modifier = Modifier,
) {
    Box(
        modifier = modifier
            .size(QingStatusDotSize)
            .clip(CircleShape)
            .background(if (online) QingStatusOnline else QingStatusOffline),
    )
}

private val QingStatusOnline = Color(0xFF1E8E3E)
private val QingStatusOffline = Color(0xFFD93025)

/** Outer padding of every shell page, so switching tabs never moves the content edge. */
val QingScreenPadding = PaddingValues(horizontal = 20.dp, vertical = 16.dp)

/** Gap between the cards and sections of a page. */
val QingSectionGap = 12.dp

/**
 * Heading above a group of cards.
 *
 * Every page uses this one style, so a section reads the same on Home, Devices and Settings
 * instead of each page choosing its own size and colour.
 */
@Composable
fun QingSectionHeader(
    title: String,
    modifier: Modifier = Modifier,
    trailing: (@Composable () -> Unit)? = null,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .padding(start = 2.dp, top = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = title,
            style = MaterialTheme.typography.titleSmall,
            fontWeight = FontWeight.SemiBold,
            color = MaterialTheme.colorScheme.primary,
            modifier = Modifier.weight(1f),
        )
        trailing?.invoke()
    }
}

/**
 * The colours that mean "root".
 *
 * Stated outright for the same reason as the status dot: the Enhanced mark must say the same
 * thing in every appearance, and `primary` is green in one and violet in the next. The fill
 * and its ink are for the opaque badge, which then reads on any background including the
 * hero gradients; [QingRootAccent] is the darker tone for icons drawn straight on a surface,
 * at roughly 4:1 against both the light and the dark ones.
 */
private val QingEnhancedFill = Color(0xFFF5A524)
private val QingEnhancedInk = Color(0xFF2B1A00)
val QingRootAccent = Color(0xFFB26A00)

val ToolboxEdition.icon: ImageVector
    get() = when (this) {
        ToolboxEdition.STANDARD -> Icons.Outlined.Shield
        ToolboxEdition.ENHANCED -> Icons.Outlined.Bolt
    }

/** Pill naming an edition: the active one in headers, or the one a module needs. */
@Composable
fun QingEditionBadge(
    edition: ToolboxEdition,
    modifier: Modifier = Modifier,
    compact: Boolean = false,
) {
    val style = LocalQingAppearance.current
    val shape = RoundedCornerShape(percent = 50)
    val enhanced = edition == ToolboxEdition.ENHANCED
    val fill = if (enhanced) QingEnhancedFill else MaterialTheme.colorScheme.surfaceContainerHighest
    val ink = if (enhanced) QingEnhancedInk else MaterialTheme.colorScheme.onSurfaceVariant
    val outline = if (enhanced) QingEnhancedFill else style.controlBorderColor
    Row(
        modifier = modifier
            .clip(shape)
            .background(fill)
            .border(style.borderWidth, outline, shape)
            .padding(
                horizontal = if (compact) 7.dp else 10.dp,
                vertical = if (compact) 2.dp else 4.dp,
            ),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Icon(
            imageVector = edition.icon,
            contentDescription = null,
            tint = ink,
            modifier = Modifier.size(if (compact) 12.dp else 14.dp),
        )
        Text(
            text = stringResource(edition.labelRes),
            style = if (compact) MaterialTheme.typography.labelSmall else MaterialTheme.typography.labelMedium,
            fontWeight = FontWeight.SemiBold,
            color = ink,
            maxLines = 1,
        )
    }
}

enum class QingNoticeTone { NEUTRAL, ROOT, ERROR }

/**
 * A card that tells the reader one thing about the current situation, and — when the shell
 * can act on it — offers the action that changes it.
 */
@Composable
fun QingNoticeCard(
    icon: ImageVector,
    body: String,
    modifier: Modifier = Modifier,
    title: String? = null,
    tone: QingNoticeTone = QingNoticeTone.NEUTRAL,
    actionLabel: String? = null,
    onAction: (() -> Unit)? = null,
) {
    val accent = when (tone) {
        QingNoticeTone.NEUTRAL -> MaterialTheme.colorScheme.primary
        QingNoticeTone.ROOT -> QingRootAccent
        QingNoticeTone.ERROR -> MaterialTheme.colorScheme.error
    }
    QingCard(modifier = modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 14.dp, bottom = if (onAction != null) 6.dp else 14.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = accent,
                modifier = Modifier
                    .padding(top = 1.dp)
                    .size(22.dp),
            )
            Column(modifier = Modifier.weight(1f)) {
                if (title != null) {
                    Text(
                        text = title,
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                        color = if (tone == QingNoticeTone.ERROR) accent else MaterialTheme.colorScheme.onSurface,
                    )
                    Spacer(Modifier.height(2.dp))
                }
                Text(
                    text = body,
                    style = MaterialTheme.typography.bodyMedium,
                    color = if (tone == QingNoticeTone.ERROR && title == null) accent else MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (actionLabel != null && onAction != null) {
                    // Pulled left by the button's own padding, so its label lines up with the text.
                    TextButton(onClick = onAction, modifier = Modifier.offset(x = (-12).dp)) {
                        Text(actionLabel)
                    }
                }
            }
        }
    }
}
