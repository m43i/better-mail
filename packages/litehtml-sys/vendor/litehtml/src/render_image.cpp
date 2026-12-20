#include "render_image.h"
#include "document.h"
#include "types.h"
#include <limits>

// Better Mail: rewritten after CSS 2.2, 10.3.2, 10.4 and 10.6.2, with box-sizing and minimum sizes.
litehtml::pixel_t litehtml::render_item_image::_render(pixel_t x, pixel_t y, const containing_block_context &containing_block_size, formatting_context* /*fmt_ctx*/, bool /*second_pass*/)
{
	const pixel_t parent_width = containing_block_size.width;
	calc_outlines(parent_width);
	const containing_block_context self_size = calculate_containing_block_context(containing_block_size);

	litehtml::size natural;
	src_el()->get_content_size(natural, containing_block_size.width);
	const bool has_ratio = natural.width > 0 && natural.height > 0;

	struct limits
	{
		pixel_t min;
		pixel_t max;

		pixel_t clamp(pixel_t val) const { return std::max(min, std::min(val, max)); }
	};
	const auto limits_of = [](const containing_block_context::typed_pixel& min, const containing_block_context::typed_pixel& max)
	{
		const bool has_min = min.type != containing_block_context::cbc_value_type_none;
		const bool has_max = max.type != containing_block_context::cbc_value_type_none;
		return limits{has_min ? std::max((pixel_t) 0, min.value) : 0,
				has_max ? std::max((pixel_t) 0, max.value) : std::numeric_limits<pixel_t>::max()};
	};
	const limits widths = limits_of(self_size.min_width, self_size.max_width);
	const limits heights = limits_of(self_size.min_height, self_size.max_height);

	// A percentage of a content-dependent height leaves the image its own proportions.
	const bool has_width = self_size.width.type != containing_block_context::cbc_value_type_auto;
	const bool has_height = self_size.height.type != containing_block_context::cbc_value_type_auto;

	pixel_t width = has_width ? std::max((pixel_t) 0, self_size.width - box_sizing_width()) : natural.width;
	pixel_t height = has_height ? std::max((pixel_t) 0, self_size.height - box_sizing_height()) : natural.height;
	if(has_width)
	{
		width = widths.clamp(width);
		if(!has_height && has_ratio) height = width * natural.height / natural.width;
	} else if(has_height)
	{
		height = heights.clamp(height);
		if(has_ratio) width = height * natural.width / natural.height;
	} else if(has_ratio)
	{
		// Too large or too small, it keeps its proportions as far as the limits allow.
		const pixel_t shrink = std::min(widths.max / width, heights.max / height);
		if(shrink < 1)
		{
			width *= shrink;
			height *= shrink;
		}
		const pixel_t grow = std::max(width > 0 ? widths.min / width : 1, height > 0 ? heights.min / height : 1);
		if(grow > 1)
		{
			width *= grow;
			height *= grow;
		}
	}
	// An image with a width and a height of its own keeps those proportions in a narrow container.
	const css_length& max_width = css().get_max_width();
	const pixel_t room = parent_width - content_offset_width();
	if(max_width.is_predefined() && max_width.predef() == width_stretch && width > room && room > 0)
	{
		height *= room / width;
		width = room;
	}
	m_pos.width = widths.clamp(width);
	m_pos.height = heights.clamp(height);
	m_pos.move_to(x + content_offset_left(), y + content_offset_top());

	return m_pos.width + content_offset_width();
}
