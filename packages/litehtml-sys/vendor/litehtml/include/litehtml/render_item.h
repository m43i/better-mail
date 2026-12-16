#ifndef LH_RENDER_ITEM_H
#define LH_RENDER_ITEM_H

#include <algorithm>
#include <memory>
#include <list>
#include <tuple>
#include "html.h"
#include "types.h"
#include "table.h"
#include "formatting_context.h"
#include "element.h"
#include "scroll_view.h"

namespace litehtml
{
    class element;

	/**
	 * Better Mail: the narrowest width that content fits in (every possible line break taken) and the
	 * width it takes when only forced line breaks end a line. CSS Sizing 3 calls them min-content and
	 * max-content. They depend on nothing around the box, so tables, floats and other boxes that shrink
	 * to fit their content are sized without laying that content out first.
	 */
	struct intrinsic_width
	{
		pixel_t min = 0;
		pixel_t max = 0;

		void include(const intrinsic_width& other)
		{
			min = std::max(min, other.min);
			max = std::max(max, other.max);
		}
		pixel_t fit(pixel_t available) const { return std::max(min, std::min(available, max)); }
	};

	/**
	 * Better Mail: whether a line can end between two neighbouring pieces of inline content.
	 */
	bool can_end_line(const render_item& before, const render_item& after);

    class render_item : public std::enable_shared_from_this<render_item>
    {
    protected:
        std::shared_ptr<element>                    m_element;
        std::weak_ptr<render_item>                  m_parent;
        std::list<std::shared_ptr<render_item>>     m_children;
        margins						                m_margins;
        margins						                m_padding;
        margins						                m_borders;
		// Better Mail: m_borders is this box's half of the borders it shares, see table_borders.
		bool										m_has_collapsed_borders = false;
		// Better Mail: an inline element that a block splits has its left side on the first part only and
		// its right side on the last.
		bool										m_has_left_side = true;
		bool										m_has_right_side = true;
		std::optional<pixel_t>						m_outlines_base;
        position					                m_pos;
        bool                                        m_skip;
        std::vector<std::shared_ptr<render_item>>   m_positioned;
    	std::shared_ptr<scroll_view>				m_scroll_view;

		// Better Mail: the margins below the content of this box that reach through its bottom edge.
		margin_strut								m_open_margin;

		// Better Mail: the intrinsic width of the content, kept for one layout pass.
		intrinsic_width								m_content_width;
		uint32_t									m_measured_in = 0;

		/**
		 * Better Mail: the intrinsic width of this box's content, without its own padding and borders.
		 */
		virtual intrinsic_width measure_content();

		containing_block_context calculate_containing_block_context(const containing_block_context& cb_context);
		void calc_cb_length(const css_length& len, pixel_t percent_base, containing_block_context::typed_pixel& out_value) const;
		virtual pixel_t _render(pixel_t /*x*/, pixel_t /*y*/, const containing_block_context& /*containing_block_size*/, formatting_context* /*fmt_ctx*/, bool /*second_pass = false*/)
		{
			return 0;
		}

    public:
        explicit render_item(std::shared_ptr<element>  src_el);

		// Better Mail: a height, min-height or max-height that has no effect in this containing
		// block: not set, or a percentage of a height that depends on the content (CSS 2.2, 10.5).
		// Better Mail: whether a child's height depends on the height of this box.
		bool has_percentage_height() const;
		static bool is_unresolved_height(const css_length& len, const containing_block_context& cb_context)
		{
			return len.is_predefined() || (len.units() == css_units_percentage && !cb_context.definite_height);
		}

        virtual ~render_item() = default;

    	pixel_t get_scroll_left() const
		{
			return m_scroll_view ? m_scroll_view->get_left() : 0;
		}

    	pixel_t get_scroll_top() const
    	{
    		return m_scroll_view ? m_scroll_view->get_top() : 0;
    	}

		void scroll_box(position& box) const
        {
        	if (m_scroll_view)
        	{
        		box.x -= m_scroll_view->get_left();
        		box.y -= m_scroll_view->get_top();
        	}
        }

    	pixel_t h_scroll(pixel_t dx)
    	{
    		return m_scroll_view ? m_scroll_view->h_scroll(dx) : 0;
    	}

    	pixel_t v_scroll(pixel_t dy)
    	{
    		return m_scroll_view ? m_scroll_view->v_scroll(dy) : 0;
    	}

		bool is_h_scrollable(const pixel_t dx) const
		{
			return m_scroll_view ? m_scroll_view->is_h_scrollable(dx) : false;
		}

		bool is_v_scrollable(const pixel_t dy) const
		{
			return m_scroll_view ? m_scroll_view->is_v_scrollable(dy) : false;
		}

        const std::list<std::shared_ptr<render_item>>& children() const { return m_children; }
        std::list<std::shared_ptr<render_item>>& children()
        {
            return m_children;
        }

    	// Access to the m_pos
        position& pos()
        {
            return m_pos;
        }

    	// Calculates the position of the element in the document
    	// This position is relative to the x and y arguments
    	// Scroll shifts are applied to the position
    	position calc_placement(int x = 0, int y = 0) const
    	{
    		position pos = m_pos;
    		pos.x += x - get_scroll_left();
    		pos.y += y - get_scroll_top();
    		return pos;
    	}

        bool skip() const
        {
            return m_skip;
        }

        void skip(bool val)
        {
            m_skip = val;
        }

        pixel_t right() const
        {
            return left() + width();
        }

        pixel_t left() const
        {
            return m_pos.left() - m_margins.left - m_padding.left - m_borders.left;
        }

        pixel_t top() const
        {
            return m_pos.top() - m_margins.top - m_padding.top - m_borders.top;
        }

        pixel_t bottom() const
        {
            return top() + height();
        }

        pixel_t height() const
        {
            return m_pos.height + m_margins.height() + m_padding.height() + m_borders.height();
        }

        pixel_t width() const
        {
            return m_pos.width + m_margins.width() + m_padding.width() + m_borders.width();
        }

        pixel_t padding_top() const
        {
            return m_padding.top;
        }

        pixel_t padding_bottom() const
        {
            return m_padding.bottom;
        }

        pixel_t padding_left() const
        {
            return m_padding.left;
        }

        pixel_t padding_right() const
        {
            return m_padding.right;
        }

        pixel_t border_top() const
        {
            return m_borders.top;
        }

        pixel_t border_bottom() const
        {
            return m_borders.bottom;
        }

        pixel_t border_left() const
        {
            return m_borders.left;
        }

        pixel_t border_right() const
        {
            return m_borders.right;
        }

        pixel_t margin_top() const
        {
            return m_margins.top;
        }

        pixel_t margin_bottom() const
        {
            return m_margins.bottom;
        }

        pixel_t margin_left() const
        {
            return m_margins.left;
        }

        pixel_t margin_right() const
        {
            return m_margins.right;
        }

        std::shared_ptr<render_item> parent() const
        {
            return m_parent.lock();
        }

        margins& get_margins()
        {
            return m_margins;
        }

        margins& get_paddings()
        {
            return m_padding;
        }

		void set_paddings(const margins& val)
		{
			m_padding = val;
		}

		// Better Mail: what percentages in the padding of a cell refer to, the width of its table.
		void outlines_base(pixel_t width) { m_outlines_base = width; }

		void collapse_borders(const margins& half)
		{
			m_borders = half;
			m_has_collapsed_borders = true;
		}

		bool has_collapsed_borders() const
		{
			return m_has_collapsed_borders;
		}

        margins& get_borders()
        {
            return m_borders;
        }

		/**
		 * Top offset to the element content. Includes paddings, margins and borders.
		 */
        pixel_t content_offset_top() const
        {
            return m_margins.top + m_padding.top + m_borders.top;
        }

		/**
		 * Bottom offset to the element content. Includes paddings, margins and borders.
		 */
        pixel_t content_offset_bottom() const
        {
            return m_margins.bottom + m_padding.bottom + m_borders.bottom;
        }

		/**
		 * Left offset to the element content. Includes paddings, margins and borders.
		 */
        /** The room a list marker takes in front of the first line, when it stands inside its item */
        pixel_t inside_marker_width() const;
        /** Whether this is the part of an element around a block that holds its left or right side */
        bool has_left_side() const { return m_has_left_side; }
        bool has_right_side() const { return m_has_right_side; }
        pixel_t content_offset_left() const
        {
            return m_margins.left + m_padding.left + m_borders.left;
        }

		/**
		 * Right offset to the element content. Includes paddings, margins and borders.
		 */
        pixel_t content_offset_right() const
        {
            return m_margins.right + m_padding.right + m_borders.right;
        }

		/**
		 * Sum of left and right offsets to the element content. Includes paddings, margins and borders.
		 */
        pixel_t content_offset_width() const
        {
            return content_offset_left() + content_offset_right();
        }

		/**
		 * Sum of top and bottom offsets to the element content. Includes paddings, margins and borders.
		 */
        pixel_t content_offset_height() const
        {
            return content_offset_top() + content_offset_bottom();
        }

		pixel_t render_offset_left() const
		{
			if(css().get_box_sizing() == box_sizing_content_box)
			{
				return m_margins.left + m_borders.left + m_padding.left;
			}
			return m_margins.left;
		}

		pixel_t render_offset_right() const
		{
			if(css().get_box_sizing() == box_sizing_content_box)
			{
				return m_margins.right + m_borders.right + m_padding.right;
			}
			return m_margins.right;
		}

		pixel_t render_offset_width() const
		{
			return render_offset_left() + render_offset_right();
		}

		pixel_t render_offset_top() const
		{
			if(css().get_box_sizing() == box_sizing_content_box)
			{
				return m_margins.top + m_borders.top + m_padding.top;
			}
			return m_margins.top;
		}

		pixel_t render_offset_bottom() const
		{
			if(css().get_box_sizing() == box_sizing_content_box)
			{
				return m_margins.bottom + m_borders.bottom + m_padding.bottom;
			}
			return m_margins.bottom;
		}

		pixel_t render_offset_height() const
		{
			return render_offset_top() + render_offset_bottom();
		}

		pixel_t box_sizing_left() const
		{
			if(css().get_box_sizing() == box_sizing_border_box)
			{
				return m_padding.left + m_borders.left;
			}
			return 0;
		}

		pixel_t box_sizing_right() const
		{
			if(css().get_box_sizing() == box_sizing_border_box)
			{
				return m_padding.right + m_borders.right;
			}
			return 0;
		}

		pixel_t box_sizing_width() const
		{
			return box_sizing_left() + box_sizing_right();
		}

		pixel_t box_sizing_top() const
		{
			if(css().get_box_sizing() == box_sizing_border_box)
			{
				return m_padding.top + m_borders.top;
			}
			return 0;
		}

		pixel_t box_sizing_bottom() const
		{
			if(css().get_box_sizing() == box_sizing_border_box)
			{
				return m_padding.bottom + m_borders.bottom;
			}
			return 0;
		}

		pixel_t box_sizing_height() const
		{
			return box_sizing_top() + box_sizing_bottom();
		}

        void parent(const std::shared_ptr<render_item>& par)
        {
            m_parent = par;
        }

        const std::shared_ptr<element>& src_el() const
        {
            return m_element;
        }

		const css_properties& css() const
		{
			return m_element->css();
		}

        void add_child(const std::shared_ptr<render_item>& ri)
        {
            m_children.push_back(ri);
            ri->parent(shared_from_this());
        }

		bool is_root() const
		{
			return m_parent.expired();
		}

        bool collapse_top_margin() const
        {
            // Better Mail: margins stay inside a box that has a layout of its own, such as a table cell.
            return m_borders.top == 0 && m_padding.top == 0 && !is_root() && !m_element->is_block_formatting_context();
        }

        bool collapse_bottom_margin() const
        {
            // Better Mail: margins stay inside a box that has a layout of its own, such as a table cell.
            return m_borders.bottom == 0 && m_padding.bottom == 0 && !is_root() && !m_element->is_block_formatting_context();
        }

        bool is_visible() const
        {
            return !(m_skip || src_el()->css().get_display() == display_none || src_el()->css().get_visibility() != visibility_visible);
        }

		pixel_t render(pixel_t x, pixel_t y, const containing_block_context& containing_block_size, formatting_context* fmt_ctx, bool second_pass = false);
		/**
		 * Better Mail: the intrinsic width of the content, measured once per layout pass.
		 */
		const intrinsic_width& content_width();
		/**
		 * Better Mail: the intrinsic width of the margin box, which also follows the width properties.
		 * Percentages depend on the container that asks, so they count as auto or zero.
		 */
		intrinsic_width outer_width();
		/**
		 * Better Mail: render into the available width, or into the width the content needs when `width`
		 * is auto and the content is narrower.
		 */
		/**
		 * Better Mail: the width a block gets in its container, without laying out its content.
		 */
		pixel_t used_width(const containing_block_context& containing_block_size);
		// Better Mail: the least width, with padding and borders, this box takes beside floats.
		pixel_t least_border_width(const containing_block_context& containing_block_size);
		pixel_t render_to_fit(pixel_t x, pixel_t y, const containing_block_context& containing_block_size, formatting_context* fmt_ctx);
		/**
		 * Better Mail: the margins that adjoin above this box, its own and those of its first content.
		 */
		margin_strut margin_above() const;
		/**
		 * Better Mail: and those below it, after it was rendered.
		 */
		margin_strut margin_below() const;
		/**
		 * Better Mail: in quirks mode the edges of a cell and of the body swallow the default margins of
		 * paragraphs and headings. https://quirks.spec.whatwg.org/#collapsing-table-quirk and the margin
		 * rules of the HTML standard
		 */
		bool swallows_default_margins() const;
		/**
		 * Better Mail: whether nothing separates the top of the box from its bottom, so that the margins
		 * on both sides adjoin.
		 */
		bool is_collapsed_through() const;
		// Better Mail: how far `position: relative` moves this box
		pointF relative_offset(const containing_block_context &containing_block_size) const;
        void apply_relative_shift(const containing_block_context &containing_block_size);
        void calc_outlines( pixel_t parent_width );
        pixel_t calc_auto_margins(pixel_t parent_width);	// returns left margin

        virtual std::shared_ptr<render_item> init();
		/**
		 * Better Mail: a table cell moves its content, text and blocks alike, to where its
		 * vertical-align puts it once the row has its height. litehtml only moved text.
		 */
		virtual void align_cell(pixel_t /*row_baseline*/) {}
		// The distance from the top of a cell to the baseline its row lines it up by.
		virtual pixel_t cell_baseline() { return height(); }
		bool is_baseline_cell() const { return !is_one_of(css().get_vertical_align(), va_top, va_middle, va_bottom) || !css().get_vertical_align_by().is_predefined(); }
		/**
		 * Get first baseline position. Default position is element bottom without bottom margin.
		 * @returns offset of the first baseline from element top
		 */
		virtual pixel_t get_first_baseline() { return height() - margin_bottom(); }
		/**
		 * Get the last baseline position.  The default position is the bottom margin edge.
		 * @returns offset of the last baseline from element top
		 */
		virtual pixel_t get_last_baseline() { return height(); }
		/**
		 * Better Mail: whether there is a line to take the baseline from.
		 */
		virtual bool has_baseline() const { return false; }

        virtual std::shared_ptr<render_item> clone()
        {
            return std::make_shared<render_item>(src_el());
        }
        std::tuple<
                std::shared_ptr<litehtml::render_item>,
                std::shared_ptr<litehtml::render_item>,
                std::shared_ptr<litehtml::render_item>
                > split_inlines();
        bool fetch_positioned();
        void render_positioned(render_type rt = render_all);
		// returns element offset related to the containing block
		std::tuple<pixel_t, pixel_t> element_static_offset(const std::shared_ptr<litehtml::render_item> &el);
        void add_positioned(const std::shared_ptr<litehtml::render_item> &el);
        void get_redraw_box(litehtml::position& pos, pixel_t x = 0, pixel_t y = 0);
        void calc_document_size( litehtml::size& sz, pixel_t x = 0, pixel_t y = 0 );
		virtual void get_inline_boxes( position::vector& /*boxes*/ ) const {};
		virtual void set_inline_boxes( position::vector& /*boxes*/ ) {};
		virtual void add_inline_box( const position& /*box*/ ) {};
		virtual void clear_inline_boxes() {};
        void draw_stacking_context( uint_ptr hdc, pixel_t x, pixel_t y, const position* clip, bool with_positioned );
        virtual void draw_children( uint_ptr hdc, pixel_t x, pixel_t y, const position* clip, draw_flag flag, int zindex );
        virtual pixel_t get_draw_vertical_offset() { return 0; }
        virtual std::shared_ptr<element> get_child_by_point(pixel_t x, pixel_t y, pixel_t client_x, pixel_t client_y, draw_flag flag, int zindex,
        	const std::function<bool(const std::shared_ptr<render_item>&)>& check);
        std::shared_ptr<element> get_element_by_point(pixel_t x, pixel_t y, pixel_t client_x, pixel_t client_y,
        	const std::function<bool(const std::shared_ptr<render_item>&)>& check);
        bool is_point_inside( pixel_t x, pixel_t y ) const;
        void dump(litehtml::dumper& cout);
		position get_placement() const;
        virtual void y_shift(pixel_t shift);

		// Better Mail: lay out only the first part of a word. Returns the rest of it, or nothing if
		// no part fits; `takes_one` asks for at least one character.
		std::shared_ptr<render_item> split_word(pixel_t available, bool takes_one);
        /**
         * Returns the boxes of rendering element. All coordinates are absolute
         *
         * @param redraw_boxes [out] resulting rendering boxes
         * @return
         */
        void get_rendering_boxes( position::vector& redraw_boxes) const;
	};
}

#endif //LH_RENDER_ITEM_H
