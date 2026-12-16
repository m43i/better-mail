#include "render_block.h"
#include "render_inline_context.h"
#include "render_block_context.h"
#include "document.h"
#include "document_container.h"
#include "html_tag.h"
#include "types.h"

void litehtml::render_item_block::place_float(const std::shared_ptr<render_item> &el, pixel_t top, const containing_block_context &self_size, formatting_context* fmt_ctx)
{
	// Better Mail: a float is never above an earlier one, and goes down to where it fits.
	top = std::max(fmt_ctx->get_cleared_top(el, top), fmt_ctx->last_float_top());
	pixel_t left = 0;
	pixel_t right = self_size.render_width;
	fmt_ctx->get_line_left_right(top, self_size.render_width, left, right);
	if(el->width() > right - left + 0.02f && right - left < self_size.render_width)
	{
		top = fmt_ctx->find_next_line_top(top, el->width(), self_size.render_width);
		fmt_ctx->get_line_left_right(top, self_size.render_width, left, right);
	}
	const bool is_left = el->src_el()->css().get_float() == float_left;
	el->pos().x = (is_left ? left : right - el->width()) + el->content_offset_left();
	el->pos().y = top + el->content_offset_top();
	fmt_ctx->add_float(el);
}

std::shared_ptr<litehtml::render_item> litehtml::render_item_block::init()
{
    std::shared_ptr<render_item> ret;

    // Initialize indexes for list items
    if(src_el()->css().get_display() == display_list_item && src_el()->css().get_list_style_type() >= list_style_type_armenian)
    {
        if (auto p = src_el()->parent())
        {
            int val = atoi(p->get_attr("start", "1"));
			for(const auto &child : p->children())
            {
                if (child == src_el())
                {
                    src_el()->set_attr("list_index", std::to_string(val).c_str());
                    break;
                }
                else if (child->css().get_display() == display_list_item)
                    val++;
            }
        }
    }
    // Split inline blocks with box blocks inside
    auto iter = m_children.begin();
    while (iter != m_children.end())
    {
        const auto& el = *iter;
        if(el->src_el()->css().get_display() == display_inline && !el->children().empty())
        {
            auto split_el = el->split_inlines();
            if(std::get<0>(split_el))
            {
                iter = m_children.erase(iter);
                iter = m_children.insert(iter, std::get<2>(split_el));
                iter = m_children.insert(iter, std::get<1>(split_el));
                iter = m_children.insert(iter, std::get<0>(split_el));

                std::get<0>(split_el)->parent(shared_from_this());
                std::get<1>(split_el)->parent(shared_from_this());
                std::get<2>(split_el)->parent(shared_from_this());
                continue;
            }
        }
        ++iter;
    }

    bool has_block_level = false;
	bool has_inlines = false;
    for (const auto& el : m_children)
    {
		if(!el->src_el()->is_float())
		{
			if (el->src_el()->is_block_box())
			{
				has_block_level = true;
			} else if (el->src_el()->is_inline())
			{
				has_inlines = true;
			}
		}
        if(has_block_level && has_inlines)
            break;
    }
    if(has_block_level)
    {
        ret = std::make_shared<render_item_block_context>(src_el());
        ret->parent(parent());

        auto doc = src_el()->get_document();
        decltype(m_children) new_children;
        decltype(m_children) inlines;
        bool not_ws_added = false;
        for (const auto& el : m_children)
        {
            if(el->src_el()->is_inline())
            {
                inlines.push_back(el);
                if(!el->src_el()->is_white_space())
                    not_ws_added = true;
            } else
            {
                if(not_ws_added)
                {
                    auto anon_el = std::make_shared<html_tag>(src_el());
                    auto anon_ri = std::make_shared<render_item_block>(anon_el);
                    for(const auto& inl : inlines)
                    {
                        anon_ri->add_child(inl);
                    }

                    not_ws_added = false;
                    new_children.push_back(anon_ri);
                    anon_ri->parent(ret);
                }
                new_children.push_back(el);
                el->parent(ret);
                inlines.clear();
            }
        }
        if(!inlines.empty() && not_ws_added)
        {
            auto anon_el = std::make_shared<html_tag>(src_el());
            auto anon_ri = std::make_shared<render_item_block>(anon_el);
            for(const auto& inl : inlines)
            {
                anon_ri->add_child(inl);
            }

            new_children.push_back(anon_ri);
            anon_ri->parent(ret);
        }
        ret->children() = new_children;
    }

    if(!ret)
    {
        ret = std::make_shared<render_item_inline_context>(src_el());
        ret->parent(parent());
        ret->children() = children();
        for (const auto &el: ret->children())
        {
            el->parent(ret);
        }
    }

    ret->src_el()->add_render(ret);

    for(auto& el : ret->children())
    {
        el = el->init();
    }

    return ret;
}

litehtml::pixel_t litehtml::render_item_block::_render(pixel_t x, pixel_t y, const containing_block_context &containing_block_size, formatting_context* fmt_ctx, bool second_pass)
{
	containing_block_context self_size = calculate_containing_block_context(containing_block_size);

	// Better Mail: limits on the width count before the content is laid out, not in a second pass.
	// With one at each level of nesting, every pass doubled the work.
	if(!(containing_block_size.size_mode & containing_block_context::size_mode_exact_width))
	{
		self_size.render_width = self_size.limited_width();
	}
	// Children see the content box.
	containing_block_context content_size = self_size;
	content_size.width.value = self_size.render_width;
	if(content_size.height.type != containing_block_context::cbc_value_type_auto) content_size.height.value -= box_sizing_height();

	pixel_t ret_width = _render_content(x, y, second_pass, content_size, fmt_ctx);

	if (css().get_display() == display_list_item && (css().get_list_style_type() != list_style_type_none || !css().get_list_style_image().empty()))
	{
		// The marker stands on a line of its own if there is no other.
		m_pos.height = std::max(m_pos.height, css().line_height().computed_value);
	}

	m_content_height = m_pos.height;
	if(src_el()->is_block_formatting_context()) m_content_height = std::max(m_content_height, fmt_ctx->get_floats_height());

	m_pos.width = self_size.render_width;
	if(self_size.width.type == containing_block_context::cbc_value_type_absolute) ret_width = m_pos.width;

	// Set block height
	if (self_size.height.type != containing_block_context::cbc_value_type_auto)
	{
		// TODO: Something wrong here
		// Percentage height from undefined containing block height is usually <= 0
		if(self_size.height.type == containing_block_context::cbc_value_type_percentage)
		{
			if (self_size.height > 0)
			{
				m_pos.height = self_size.height;
			}
		} else
		{
			m_pos.height = self_size.height;
		}
		m_pos.height -= box_sizing_height();
	} else if (src_el()->is_block_formatting_context())
	{
		// add the floats' height to the block height
		pixel_t floats_height = fmt_ctx->get_floats_height();
		if (floats_height > m_pos.height)
		{
			m_pos.height = floats_height;
		}
	}
	// Fix height with min-height attribute
	if(self_size.min_height.type != containing_block_context::cbc_value_type_none)
	{
		if(m_pos.height < self_size.min_height)
		{
			m_pos.height = self_size.min_height;
		}
	} else if(m_pos.height < 0)
	{
		m_pos.height = 0;
	}

	// Fix width with max-width attribute
	if(self_size.max_height.type != containing_block_context::cbc_value_type_none)
	{
		if(m_pos.height > self_size.max_height)
		{
			m_pos.height = self_size.max_height;
		}
	}

    // calculate the final position
    m_pos.move_to(x, y);
    m_pos.x += content_offset_left();
    m_pos.y += content_offset_top();

    if (src_el()->css().get_display() == display_list_item)
    {
        string list_image = src_el()->css().get_list_style_image();
        if (!list_image.empty())
        {
            size sz;
            string list_image_baseurl = src_el()->css().get_list_style_image_baseurl();
            src_el()->get_document()->container()->get_image_size(list_image.c_str(), list_image_baseurl.c_str(), sz);
            if (m_pos.height < sz.height)
            {
				m_pos.height = sz.height;
            }
        }
    }

    return ret_width + content_offset_width();
}

void litehtml::render_item_block::shift_content(pixel_t shift)
{
	for(const auto& child : m_children) child->y_shift(shift);
}

litehtml::pixel_t litehtml::render_item_block::cell_baseline()
{
	return has_baseline() ? get_first_baseline() : content_offset_top() + m_content_height;
}

void litehtml::render_item_block::align_cell(pixel_t row_baseline)
{
	pixel_t shift = 0;
	if(is_baseline_cell()) shift = row_baseline - cell_baseline();
	else if(css().get_vertical_align() == va_middle) shift = (m_pos.height - m_content_height) / 2;
	else if(css().get_vertical_align() == va_bottom) shift = m_pos.height - m_content_height;
	if(shift > 0) shift_content(shift);
}
