#ifndef LITEHTML_RENDER_INLINE_CONTEXT_H
#define LITEHTML_RENDER_INLINE_CONTEXT_H

#include "render_block.h"
#include "line_box.h"

namespace litehtml
{
	/**
	 * An inline formatting context is established by a block container box that contains no block-level boxes.
	 * https://www.w3.org/TR/CSS22/visuren.html#inline-formatting
	 */
	class render_item_inline_context : public render_item_block
	{
	protected:
		std::vector<line_box> m_lines;

		intrinsic_width measure_content() override;
		pixel_t _render_content(pixel_t x, pixel_t y, bool second_pass, const containing_block_context &self_size, formatting_context* fmt_ctx) override;
		void shift_content(pixel_t shift) override;

	private:
		static void collect_pieces(render_item& parent, std::vector<inline_piece>& pieces);
		static void shift_children(render_item& parent, pixel_t shift);
		pixel_t first_line_indent(const containing_block_context& self_size) const;

	public:
		explicit render_item_inline_context(std::shared_ptr<element>  src_el) : render_item_block(std::move(src_el))
		{}

		std::shared_ptr<render_item> clone() override
		{
			return std::make_shared<render_item_inline_context>(src_el());
		}

		pixel_t get_first_baseline() override;
		pixel_t get_last_baseline() override;
		bool has_baseline() const override { return !m_lines.empty(); }
	};
}

#endif //LITEHTML_RENDER_INLINE_CONTEXT_H
