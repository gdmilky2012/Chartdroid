theme = {
    palette = { body = 0.75, accent = 0.9 },
}

script.on_event(defines.events.on_draw_button, function(event)
    event.default()
    draw.rect(event.x, event.y, event.x + event.w, event.y + event.h, fade(colors.accent, event.hover), event.rounding, 1)
end)
