#include "render_table.h"
#include "document.h"
#include "iterators.h"


litehtml::render_item_table::render_item_table(std::shared_ptr<element> _src_el) :
        render_item(std::move(_src_el)),
        m_border_spacing_x(0),
        m_border_spacing_y(0)
{
}

litehtml::pixel_t litehtml::render_item_table::_render(pixel_t x, pixel_t y, const containing_block_context &containing_block_size, formatting_context* fmt_ctx, bool /*second_pass*/)
{
    if (!m_grid) return 0;

	containing_block_context self_size = calculate_containing_block_context(containing_block_size);
    const bool is_fixed_layout = css().get_table_layout() == table_layout_fixed && !css().get_width().is_predefined();

    // Better Mail: the table takes the width it is given, or as much of the container as its content
    // can use, and never less than its content needs.
    content_width();
    const pixel_t spacing = column_spacing();
    const pixel_t narrowest = m_grid->min_columns_width() + spacing;
    pixel_t table_width = self_size.render_width;
    if (self_size.width.type == containing_block_context::cbc_value_type_auto)
    {
        table_width = std::min(table_width, m_grid->max_columns_width(true) + spacing);
    }
    if (self_size.max_width.type != containing_block_context::cbc_value_type_none)
    {
        table_width = std::min(table_width, self_size.max_width.value);
    }
    if (self_size.min_width.type != containing_block_context::cbc_value_type_none)
    {
        table_width = std::max(table_width, self_size.min_width.value);
    }
    table_width = std::max(table_width, narrowest);
    m_grid->distribute_columns_width(table_width - spacing, is_fixed_layout);
    m_grid->calc_horizontal_positions(m_border_spacing_x, css().is_rtl());

    // render cells with computed width
    for (int row = 0; row < m_grid->rows_count(); row++)
    {
        for (int col = 0; col < m_grid->cols_count(); col++)
        {
            table_cell* cell = m_grid->cell(col, row);
            if (cell->el)
            {
                int span_col = col + cell->colspan - 1;
                if (span_col >= m_grid->cols_count())
                {
                    span_col = m_grid->cols_count() - 1;
                }
                const pixel_t cell_left = std::min(m_grid->column(col).left, m_grid->column(span_col).left);
                const pixel_t cell_width = std::max(m_grid->column(col).right, m_grid->column(span_col).right) - cell_left;
                cell->el->outlines_base(table_width);

                cell->el->render(cell_left, 0, self_size.new_width(cell_width), fmt_ctx);
                cell->el->pos().width = cell_width - cell->el->content_offset_width();

                // Better Mail: a cell is at least as tall as its height property. Percentages of the
                // table's height apply to rows only.
                const css_length& cell_height = cell->el->css().get_height();
                if (!cell_height.is_predefined() && cell_height.units() != css_units_percentage)
                {
                    pixel_t specified = src_el()->get_document()->to_pixels(cell_height, cell->el->css().get_font_metrics(), 0);
                    // https://quirks.spec.whatwg.org/#the-table-cell-height-box-sizing-quirk
                    const pixel_t edges = src_el()->get_document()->mode() == quirks_mode ?
                            cell->el->content_offset_height() : cell->el->box_sizing_height();
                    cell->el->pos().height = std::max(cell->el->pos().height, specified - edges);
                }
            }
        }
    }

    // calculate block height
    pixel_t block_height = 0;
	if(self_size.height.type != containing_block_context::cbc_value_type_auto && self_size.height > 0)
	{
		block_height = self_size.height - (m_padding.height() + m_borders.height());
	}

    // calculate minimum height from m_css.get_min_height()
    pixel_t min_height = 0;
    if (!is_unresolved_height(css().get_min_height(), containing_block_size))
    {
		min_height = css().get_min_height().calc_percent(containing_block_size.height);
    }

    pixel_t minimum_table_height = std::max(block_height, min_height);

    m_grid->calc_rows_height(minimum_table_height, m_border_spacing_y);
    m_grid->calc_vertical_positions(m_border_spacing_y);

    // Better Mail: rows count without cells, and so does the height of a table without rows.
    pixel_t table_height = m_grid->rows_count() ? m_grid->row(m_grid->rows_count() - 1).bottom + m_border_spacing_y : minimum_table_height;

    // place cells vertically
    for (int col = 0; col < m_grid->cols_count(); col++)
    {
        for (int row = 0; row < m_grid->rows_count(); row++)
        {
            table_cell* cell = m_grid->cell(col, row);
            if (cell->el)
            {
                int span_row = row + cell->rowspan - 1;
                if (span_row >= m_grid->rows_count())
                {
                    span_row = m_grid->rows_count() - 1;
                }
                const pixel_t cell_height = m_grid->row(span_row).bottom - m_grid->row(row).top;
                // Better Mail: content with a percentage height sized the row as if its height were
                // auto. It fills the row now that the row is sized, but as in browsers only in a
                // cell or table that has a height of its own, even one that came to nothing.
                const css_length& own_height = cell->el->css().get_height();
                if (((!own_height.is_predefined() && own_height.units() != css_units_percentage) ||
                        !css().get_height().is_predefined()) &&
                    cell->el->has_percentage_height())
                {
                    const pixel_t left = cell->el->pos().x - cell->el->content_offset_left();
                    const pixel_t content_width = cell->el->pos().width;
                    cell->el->render(left, 0, self_size.new_width_height(content_width + cell->el->content_offset_width(),
                            cell_height, containing_block_context::size_mode_exact_height), fmt_ctx, true);
                    cell->el->pos().width = content_width;
                }
                cell->el->pos().y = m_grid->row(row).top + cell->el->content_offset_top();
                cell->el->pos().height = cell_height - cell->el->content_offset_height();
                cell->el->align_cell(m_grid->row(row).baseline);
            }
        }
    }

    // Render table captions
    // Table border doesn't round the caption, so we have to start caption in the border position
    pixel_t top_captions = -border_top();

    for (auto& caption : m_grid->captions())
    {
		if(caption->css().get_caption_side() == caption_side_top)
		{
			caption->render(-border_left(), top_captions, self_size.new_width(table_width + border_left() + border_right()), fmt_ctx);
			top_captions += caption->height();
		}
    }

    if (top_captions != 0)
    {
        // Add border height to get the top of cells
        top_captions += border_top();

        // Save caption height for draw_background
		m_grid->top_captions_height(top_captions);

        // Move table cells to the bottom side
        for (int row = 0; row < m_grid->rows_count(); row++)
        {
            m_grid->row(row).el_row->pos().y += top_captions;
            for (int col = 0; col < m_grid->cols_count(); col++)
            {
                table_cell* cell = m_grid->cell(col, row);
                if (cell->el)
                {
                    cell->el->pos().y += top_captions;
                }
            }
        }
    }

	pixel_t bottom_captions = 0;

	for (auto& caption : m_grid->captions())
	{
		if(caption->css().get_caption_side() == caption_side_bottom)
		{
			caption->render(-border_left(), table_height + top_captions + bottom_captions, self_size.new_width(table_width + border_left() + border_right()), fmt_ctx);
			bottom_captions += caption->height();
		}
	}

	m_pos.move_to(x + content_offset_left(), y + content_offset_top());
	m_pos.width = table_width;
	m_pos.height = table_height + top_captions + bottom_captions;

	return narrowest + content_offset_width();
}

litehtml::pixel_t litehtml::render_item_table::column_spacing() const
{
	return m_grid->cols_count() ? m_border_spacing_x * (pixel_t) (m_grid->spaced_columns() + 1) : 0;
}

litehtml::intrinsic_width litehtml::render_item_table::measure_content()
{
	intrinsic_width ret;
	if(!m_grid) return ret;
	const bool is_fixed_layout = css().get_table_layout() == table_layout_fixed && !css().get_width().is_predefined();
	m_grid->measure_columns(is_fixed_layout, src_el()->get_document()->mode() == quirks_mode, m_border_spacing_x);
	const pixel_t spacing = column_spacing();
	ret.min = m_grid->min_columns_width() + spacing;
	ret.max = std::max(ret.min, m_grid->max_columns_width(false) + spacing);
	// Better Mail: the columns of a fixed table ignore their content, so in browsers a table with a
	// share of its container asks for all the room there is.
	if(is_fixed_layout && css().get_width().units() == css_units_percentage) ret.max = table_grid::widest;
	for(const auto& caption : m_grid->captions())
	{
		ret.min = std::max(ret.min, caption->outer_width().min);
		ret.max = std::max(ret.max, ret.min);
	}
	return ret;
}

std::shared_ptr<litehtml::render_item> litehtml::render_item_table::init()
{
    // Better Mail: the header goes above the other rows and the footer below them, wherever they are
    // in the document.
    const auto rank = [](const std::shared_ptr<render_item>& el)
    {
        const auto display = el->css().get_display();
        return display == display_table_header_group ? 0 : display == display_table_footer_group ? 2 : 1;
    };
    m_children.sort([&](const auto& a, const auto& b) { return rank(a) < rank(b); });

    // Initialize Grid
    m_grid = std::make_unique<table_grid>();

    go_inside_table 		table_selector;
    table_rows_selector		row_selector;
    table_cells_selector	cell_selector;

    elements_iterator row_iter(false, &table_selector, &row_selector);

    row_iter.process(shared_from_this(), [&](std::shared_ptr<render_item>& el, iterator_item_type /*item_type*/)
        {
            m_grid->begin_row(el);


            elements_iterator cell_iter(true, &table_selector, &cell_selector);
            cell_iter.process(el, [&](std::shared_ptr<render_item>& el, iterator_item_type item_type)
                {
					if(item_type != iterator_item_type_end_parent)
					{
						el = el->init();
						m_grid->add_cell(el);
					}
                });
        });

    for (auto& el : m_children)
    {
        if (el->src_el()->css().get_display() == display_table_caption)
        {
            el = el->init();
            m_grid->captions().push_back(el);
        }
    }

	// Better Mail: widths on column elements
	for(const auto& el : m_children)
	{
		if(el->css().get_display() == display_table_column)
		{
			m_grid->add_column_element(el->src_el());
		} else if(el->css().get_display() == display_table_column_group)
		{
			bool has_columns = false;
			for(const auto& child : el->children())
			{
				if(child->css().get_display() != display_table_column) continue;
				m_grid->add_column_element(child->src_el());
				has_columns = true;
			}
			if(!has_columns) m_grid->add_column_element(el->src_el());
		}
	}

    m_grid->finish();

	if(src_el()->css().get_border_collapse() == border_collapse_separate)
	{
		// Better Mail: spacing goes around columns, there is none without them.
		auto fm = css().get_font_metrics();
		document::ptr doc = src_el()->get_document();
		m_border_spacing_x = doc->to_pixels(src_el()->css().get_border_spacing_x(), fm, 0);
		m_border_spacing_y = m_grid->cols_count() ? doc->to_pixels(src_el()->css().get_border_spacing_y(), fm, 0) : 0;
	} else
	{
		m_border_spacing_x	= 0;
		m_border_spacing_y	= 0;
		m_shared_borders = std::make_unique<table_borders>(*m_grid, css());
		collapse_borders(m_shared_borders->outer_half());
	}

    src_el()->add_render(shared_from_this());

    return shared_from_this();
}

// Better Mail: an inline table stands on the baseline of its first row.
litehtml::pixel_t litehtml::render_item_table::get_first_baseline()
{
	if(!m_grid || !m_grid->rows_count()) return render_item::get_first_baseline();
	const auto& row = m_grid->row(0);
	pixel_t baseline = row.baseline;
	bool is_on_baseline = false;
	for(int col = 0; col < m_grid->cols_count(); col++)
	{
		const auto& cell = m_grid->cell(col, 0)->el;
		is_on_baseline = is_on_baseline || (cell && cell->is_baseline_cell());
	}
	// Without a cell on the baseline the row stands on the lowest content edge.
	for(int col = 0; col < m_grid->cols_count() && !is_on_baseline; col++)
	{
		const auto& cell = m_grid->cell(col, 0)->el;
		if(cell) baseline = std::max(baseline, cell->pos().bottom() - m_grid->top_captions_height() - row.top);
	}
	return content_offset_top() + row.top + baseline + m_grid->top_captions_height();
}

void litehtml::render_item_table::draw_children(uint_ptr hdc, pixel_t x, pixel_t y, const position* clip, draw_flag flag, int zindex)
{
    if (!m_grid) return;

    position pos = m_pos;
    pos.x += x;
    pos.y += y;
    for (auto& caption : m_grid->captions())
    {
        if (flag == draw_block)
        {
            caption->src_el()->draw(hdc, pos.x, pos.y, clip, caption);
        }
        caption->draw_children(hdc, pos.x, pos.y, clip, flag, zindex);
    }
    for (int row = 0; row < m_grid->rows_count(); row++)
    {
        if (flag == draw_block)
        {
            m_grid->row(row).el_row->src_el()->draw_background(hdc, pos.x, pos.y, clip, m_grid->row(row).el_row);
        }
        for (int col = 0; col < m_grid->cols_count(); col++)
        {
            table_cell* cell = m_grid->cell(col, row);
            if (cell->el)
            {
                if (flag == draw_block)
                {
                    cell->el->src_el()->draw(hdc, pos.x, pos.y, clip, cell->el);
                }
                cell->el->draw_children(hdc, pos.x, pos.y, clip, flag, zindex);
            }
        }
    }
    if (flag == draw_block && m_shared_borders)
    {
        m_shared_borders->draw(hdc, pos.x, pos.y, clip, *m_grid, src_el()->get_document()->container());
    }
}

litehtml::pixel_t litehtml::render_item_table::get_draw_vertical_offset()
{
    if(m_grid)
    {
        return m_grid->top_captions_height();
    }
    return 0;
}

void litehtml::render_item_table_row::get_inline_boxes( position::vector& boxes ) const
{
	position pos;
	for(auto& el : m_children)
	{
		if(el->src_el()->css().get_display() == display_table_cell)
		{
			pos.x		= el->left() + el->margin_left();
			pos.y		= el->top() - m_padding.top - m_borders.top;

			pos.width	= el->right() - pos.x - el->margin_right() - el->margin_left();
			pos.height	= el->height() + m_padding.top + m_padding.bottom + m_borders.top + m_borders.bottom;

			boxes.push_back(pos);
		}
	}
}
