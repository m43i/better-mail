#include "render_block_context.h"
#include "document.h"
#include "types.h"

litehtml::pixel_t litehtml::render_item_block_context::_render_content(pixel_t /*x*/, pixel_t /*y*/, bool second_pass, const containing_block_context &self_size, formatting_context* fmt_ctx)
{
    element_position el_position;

	pixel_t ret_width = 0;
	// Better Mail: the bottom of the last box, and the margins that adjoin below it. A margin above
	// the first box belongs to the box around this one when nothing separates the two, and that box
	// has already made room for it.
	pixel_t last_bottom = 0;
	margin_strut gap;
	bool is_at_top = collapse_top_margin();
	const bool swallows_quirky = swallows_default_margins();
	bool is_above_first = swallows_quirky;
	m_open_margin = margin_strut();

	// A marker inside a list item that starts with a block stands on a line of its own.
	if(inside_marker_width() > 0)
	{
		last_bottom = css().line_height().css_value.is_predefined() ? css().get_font_metrics().height : css().line_height().computed_value;
		is_at_top = is_above_first = false;
	}

    // Better Mail: the align attribute of old HTML positions the blocks inside as well as the text.
    const bool center = css().get_text_align() == text_align_legacy_center;
    const bool right = css().get_text_align() == text_align_legacy_right;

    const bool is_rtl = css().is_rtl() && css().get_text_align() != text_align_legacy_left;

    for (const auto& el : m_children)
    {
        // we don't need to process absolute and fixed positioned element on the second pass
        if (second_pass)
        {
            el_position = el->src_el()->css().get_position();
            if ((el_position == element_position_absolute || el_position == element_position_fixed)) continue;
        }

        if(el->src_el()->css().get_float() != float_none)
        {
            el->render_to_fit(0, 0, self_size, fmt_ctx);
            place_float(el, last_bottom + (is_at_top ? 0 : gap.sum()), self_size, fmt_ctx);
            ret_width = std::max(ret_width, el->right());
        } else if(el->src_el()->css().get_display() != display_none)
        {
            if(el->src_el()->css().get_position() == element_position_absolute || el->src_el()->css().get_position() == element_position_fixed)
            {
				el->render_to_fit(0, last_bottom + (is_at_top ? 0 : gap.sum()), self_size, fmt_ctx);
            } else
            {
                el->calc_outlines(self_size.width);
                margin_strut above = el->margin_above();
                if(is_above_first) above.quirky = 0;
                gap.add(above);
                // The top of the border of this child
                pixel_t child_top = last_bottom + (is_at_top ? 0 : gap.sum());
                const pixel_t cleared_top = fmt_ctx->get_cleared_top(el, child_top);
                const bool is_cleared = cleared_top > child_top;
                if(is_cleared)
                {
                    child_top = cleared_top;
                    is_at_top = false;
                }

                // Better Mail: what starts a context of its own, a table or a picture stands beside floats,
                // or below them where they leave too little room. Its margins may reach under them.
                pixel_t child_x = 0;
                pixel_t child_width = self_size.render_width;
                const bool is_table = el->css().get_display() == display_table;
                const bool sizes_itself = is_table || el->src_el()->is_replaced();
                if((sizes_itself || el->src_el()->is_block_formatting_context()) && fmt_ctx->has_floats())
                {
                    const pixel_t needed = el->least_border_width(self_size);
                    while(true)
                    {
                        pixel_t line_left = 0;
                        pixel_t line_right = child_width;
                        fmt_ctx->get_line_left_right(child_top, self_size.render_width, line_left, line_right);
                        const bool is_beside = line_left > 0 || line_right < self_size.render_width;
                        const pixel_t left = line_left > 0 ? std::max(el->margin_left(), line_left) : el->margin_left();
                        const pixel_t right = line_right < self_size.render_width ?
                                std::min(self_size.render_width - el->margin_right(), line_right) : self_size.render_width - el->margin_right();
                        pixel_t below = 0;
                        if(!is_beside || right - left >= needed || !fmt_ctx->next_float_bottom(child_top, below))
                        {
                            child_x = left - el->margin_left();
                            child_width = right - left + el->margin_left() + el->margin_right();
                            break;
                        }
                        child_top = below;
                        is_at_top = false;
                    }
                }

                // Auto margins, and the alignment of old HTML, share out the room beside the box.
                const auto shift = [&]
                {
                    pixel_t ret = el->calc_auto_margins(child_width);
                    const pixel_t space = child_width - el->width();
                    if((center || right || is_rtl) && space > 0) ret += center ? space / 2 : space;
                    return ret;
                };

                // Boxes are placed by their margin edge, which lies above by their own margin only.
                child_top -= el->margin_top();
                pixel_t rw;
                if(sizes_itself)
                {
                    const auto room = self_size.new_width(el->css().get_width().is_predefined() ? child_width : self_size.render_width);
                    rw = is_table ? el->render_to_fit(child_x, child_top, room, fmt_ctx) : el->render(child_x, child_top, room, fmt_ctx);
                    el->pos().x += shift();
                } else
                {
                    // The floats inside need to know where the box is.
                    const auto room = self_size.new_width(el->css().get_width().is_predefined() ? child_width : self_size.render_width);
                    el->pos().width = el->used_width(room);
                    rw = el->render(child_x + shift(), child_top, room, fmt_ctx);
                    el->calc_auto_margins(child_width);
                }
                if (rw > ret_width)
                {
                    ret_width = rw;
				}
                if(el->is_collapsed_through())
                {
                    if(is_cleared)
                    {
                        // Its margins still adjoin each other and what follows.
                        last_bottom = el->top();
                        gap = margin_strut();
                        gap.add(el->margin_top());
                    }
                    // Empty default margins at the top go as well.
                    if(!(is_above_first && el->css().is_bottom_margin_quirky() && el->css().is_top_margin_quirky())) gap.add(el->margin_below());
                } else
                {
                    last_bottom = el->bottom() - el->margin_bottom();
                    gap = el->margin_below();
                    is_at_top = false;
                    is_above_first = false;
                }

                if (el->src_el()->css().get_position() == element_position_relative)
                {
                    el->apply_relative_shift(self_size);
                }
            }
        }
    }

    if (self_size.height.type != containing_block_context::cbc_value_type_auto  && self_size.height > 0)
    {
        m_pos.height = self_size.height;
    } else
    {
        m_pos.height = last_bottom;
        if(collapse_bottom_margin())
        {
            m_open_margin = gap;
        } else if(!is_at_top)
        {
            if(swallows_quirky) gap.quirky = 0;
            m_pos.height = std::max((pixel_t) 0, last_bottom + gap.sum());
        }
    }

    return ret_width;
}

litehtml::pixel_t litehtml::render_item::inside_marker_width() const
{
	const auto first_child = [](const render_item& el)
	{
		return std::find_if(el.children().begin(), el.children().end(), [](const auto& child)
			{
				return child->css().get_display() != display_none && child->css().get_float() == float_none &&
					!is_one_of(child->css().get_position(), element_position_absolute, element_position_fixed);
			});
	};
	const auto is_text = [](const render_item& el) { return el.src_el()->tag() == empty_id && el.css().get_display() == display_block; };
	if(css().get_display() == display_list_item)
	{
		// The text of an item that holds blocks as well starts behind the marker.
		const auto first = first_child(*this);
		return first != m_children.end() && is_text(**first) ? 0 : src_el()->inside_marker_width();
	}
	if(!is_text(*this)) return 0;
	const auto item = parent();
	if(!item || item->css().get_display() != display_list_item) return 0;
	const auto first = first_child(*item);
	return first != item->children().end() && first->get() == this ? item->src_el()->inside_marker_width() : 0;
}

bool litehtml::render_item::swallows_default_margins() const
{
	return (css().get_display() == display_table_cell || src_el()->is_body()) && src_el()->get_document()->mode() == quirks_mode;
}

litehtml::margin_strut litehtml::render_item::margin_above() const
{
	const auto own = [](const render_item& el)
	{
		margin_strut ret;
		const auto& margin = el.css().get_margins().top;
		ret.add(margin.is_predefined() ? 0 : el.margin_top(), el.css().is_top_margin_quirky());
		return ret;
	};
	margin_strut ret = own(*this);
	if(!collapse_top_margin()) return ret;
	bool has_float = false;
	for(const auto& child : m_children)
	{
		const auto& css = child->css();
		has_float = has_float || css.get_float() != float_none;
		if(css.get_display() == display_none || css.get_float() != float_none ||
			is_one_of(css.get_position(), element_position_absolute, element_position_fixed)) continue;
		if(!child->src_el()->is_block_box()) break;
		// What moves below a float takes its margin with it.
		if(has_float && css.get_clear() != clear_none) break;
		child->calc_outlines(m_pos.width);
		margin_strut above = child->margin_above();
		if(child->is_collapsed_through()) above.add(child->margin_bottom(), css.is_bottom_margin_quirky());
		if(swallows_default_margins()) above.quirky = 0;
		ret.add(above);
		if(!child->is_collapsed_through()) break;
	}
	return ret;
}

litehtml::margin_strut litehtml::render_item::margin_below() const
{
	margin_strut ret = m_open_margin;
	// At the bottom of a cell, only paragraphs and empty blocks lose their default margin.
	ret.add(m_margins.bottom, css().is_bottom_margin_quirky() && (src_el()->tag() == _p_ || (css().is_top_margin_quirky() && is_collapsed_through())));
	return ret;
}

// An inline element that shows nothing, not even a side.
static bool is_empty_inline(litehtml::render_item& el)
{
	return el.css().get_display() == litehtml::display_inline && el.content_offset_width() == 0 &&
		std::all_of(el.children().begin(), el.children().end(), [](const auto& child)
			{
				return child->src_el()->is_white_space() || is_empty_inline(*child);
			});
}

bool litehtml::render_item::is_collapsed_through() const
{
	if(!collapse_top_margin() || !collapse_bottom_margin() || src_el()->is_replaced() ||
		!is_one_of(css().get_display(), display_block, display_list_item)) return false;
	// A marker stands on a line.
	if(css().get_display() == display_list_item &&
		(css().get_list_style_type() != list_style_type_none || !css().get_list_style_image().empty())) return false;
	const auto is_set = [](const css_length& len) { return !len.is_predefined() && len.val() > 0; };
	if(is_set(css().get_height()) || is_set(css().get_min_height())) return false;
	for(const auto& child : m_children)
	{
		const auto& css = child->css();
		if(css.get_display() == display_none || css.get_float() != float_none || child->src_el()->is_white_space() ||
			is_one_of(css.get_position(), element_position_absolute, element_position_fixed)) continue;
		if(css.get_display() == display_inline)
		{
			if(is_empty_inline(*child)) continue;
			return false;
		}
		if(!child->src_el()->is_block_box() || !child->is_collapsed_through()) return false;
	}
	return true;
}

namespace
{
	// Floats, positioned parts and what holds no line have no baseline to give.
	bool gives_baseline(const std::shared_ptr<litehtml::render_item>& el)
	{
		const auto& css = el->css();
		return css.get_display() != litehtml::display_none && css.get_float() == litehtml::float_none &&
			!is_one_of(css.get_position(), litehtml::element_position_absolute, litehtml::element_position_fixed) &&
			el->has_baseline();
	}
}

bool litehtml::render_item_block_context::has_baseline() const
{
	return std::any_of(m_children.begin(), m_children.end(), gives_baseline);
}

litehtml::pixel_t litehtml::render_item_block_context::get_first_baseline()
{
	const auto item = std::find_if(m_children.begin(), m_children.end(), gives_baseline);
	if(item == m_children.end()) return height() - margin_bottom();
	return content_offset_top() + (*item)->top() + (*item)->get_first_baseline();
}

litehtml::pixel_t litehtml::render_item_block_context::get_last_baseline()
{
	const auto item = std::find_if(m_children.rbegin(), m_children.rend(), gives_baseline);
	if(item == m_children.rend()) return height();
	return content_offset_top() + (*item)->top() + (*item)->get_last_baseline();
}
